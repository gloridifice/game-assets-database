use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub(super) const MAX_BYTES: u64 = 256 * 1024 * 1024;

fn u32_at(bytes: &[u8]) -> u64 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as u64
}

/// Check the GLB envelope and that core geometry/image storage is self-contained.
pub(super) fn validate(path: &Path) -> Result<()> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    ensure!((28..=MAX_BYTES).contains(&size), "Invalid GLB size");
    let mut h = [0; 20];
    f.read_exact(&mut h)?;
    ensure!(
        &h[..4] == b"glTF" && u32_at(&h[4..]) == 2 && u32_at(&h[8..]) == size,
        "Invalid GLB v2 header"
    );
    let json_len = u32_at(&h[12..]);
    ensure!(
        &h[16..] == b"JSON"
            && json_len > 0
            && json_len.is_multiple_of(4)
            && json_len <= (size - 20).min(32 * 1024 * 1024),
        "Invalid GLB JSON chunk"
    );
    let mut bytes = vec![0; json_len as usize];
    f.read_exact(&mut bytes)?;
    let j: Value = serde_json::from_slice(&bytes).context("Invalid GLB JSON")?;
    ensure!(j["asset"]["version"] == "2.0", "Invalid glTF version");
    let mut bin = None;
    let mut offset = 20 + json_len;
    while offset < size {
        f.read_exact(&mut h[..8])?;
        let len = u32_at(&h);
        ensure!(
            len.is_multiple_of(4) && offset + 8 + len <= size,
            "Truncated GLB chunk"
        );
        if &h[4..8] == b"BIN\0" {
            ensure!(
                offset == 20 + json_len && bin.is_none(),
                "Misplaced GLB BIN chunk"
            );
            bin = Some(len);
        } else {
            ensure!(&h[4..8] != b"JSON", "Duplicate GLB JSON chunk");
        }
        f.seek(SeekFrom::Current(len as i64))?;
        offset += 8 + len;
    }
    let buffers = j["buffers"].as_array().context("No GLB buffers")?;
    let mut lengths = vec![];
    for (i, buffer) in buffers.iter().enumerate() {
        let len = buffer["byteLength"]
            .as_u64()
            .context("Invalid GLB buffer length")?;
        if let Some(uri) = buffer.get("uri") {
            ensure!(data_len(uri)? == len, "Invalid embedded GLB buffer");
        } else {
            ensure!(
                i == 0 && bin.is_some_and(|b| len <= b && b - len < 4),
                "Invalid GLB BIN length"
            );
        }
        lengths.push(len);
    }
    let views = j["bufferViews"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let range = |view: &Value| -> Result<()> {
        let i = index(&view["buffer"])?;
        let start = view.get("byteOffset").map(index).transpose()?.unwrap_or(0) as u64;
        let len = view["byteLength"]
            .as_u64()
            .context("Invalid buffer view length")?;
        ensure!(
            len > 0
                && start
                    .checked_add(len)
                    .is_some_and(|end| lengths.get(i).is_some_and(|&n| end <= n)),
            "GLB view exceeds buffer length"
        );
        Ok(())
    };
    for view in views {
        range(view)?;
        for name in ["EXT_meshopt_compression", "KHR_meshopt_compression"] {
            if let Some(compressed) = view["extensions"].get(name) {
                range(compressed)?;
            }
        }
    }
    for image in j["images"].as_array().into_iter().flatten() {
        if let Some(uri) = image.get("uri") {
            ensure!(data_len(uri)? > 0, "Empty embedded GLB image");
        } else {
            ensure!(
                index(&image["bufferView"])? < views.len() && image["mimeType"].as_str().is_some(),
                "Invalid embedded GLB image"
            );
        }
    }
    // Extension-provided references must not make a browser fetch another resource.
    fn no_external(value: &Value) -> Result<()> {
        match value {
            Value::Object(entries) => {
                for (key, val) in entries {
                    if key == "uri" {
                        data_len(val)?;
                    } else if key != "extras" {
                        no_external(val)?;
                    }
                }
            }
            Value::Array(values) => {
                for v in values {
                    no_external(v)?;
                }
            }
            _ => (),
        }
        Ok(())
    }
    no_external(&j)?;
    let meshes = j["meshes"].as_array().context("GLB has no meshes")?;
    let nodes = j["nodes"].as_array().context("GLB has no nodes")?;
    let scenes = j["scenes"].as_array().context("GLB has no scenes")?;
    let accessors = j["accessors"].as_array().context("GLB has no accessors")?;
    let scene = j.get("scene").map(index).transpose()?.unwrap_or(0);
    let roots = scenes
        .get(scene)
        .and_then(|s| s["nodes"].as_array())
        .context("GLB has no scene roots")?;
    let mut visited = vec![false; nodes.len()];
    let mut pending = roots.iter().collect::<Vec<_>>();
    let mut geometry = false;
    while let Some(node) = pending.pop() {
        let i = index(node)?;
        let n = nodes.get(i).context("Invalid scene node")?;
        if std::mem::replace(&mut visited[i], true) {
            continue;
        }
        if let Some(mesh) = n.get("mesh") {
            let primitives = meshes
                .get(index(mesh)?)
                .and_then(|m| m["primitives"].as_array())
                .context("Invalid GLB mesh")?;
            for primitive in primitives {
                let a = accessors
                    .get(index(&primitive["attributes"]["POSITION"])?)
                    .context("Invalid GLB POSITION accessor")?;
                ensure!(
                    a["type"] == "VEC3" && a["count"].as_u64().is_some_and(|n| n > 0),
                    "Empty GLB POSITION accessor"
                );
                if let Some(view) = a.get("bufferView") {
                    ensure!(index(view)? < views.len(), "Invalid GLB POSITION view");
                }
                geometry = true;
            }
        }
        pending.extend(n["children"].as_array().into_iter().flatten());
    }
    ensure!(geometry, "GLB has no visible scene geometry");
    Ok(())
}

fn index(v: &Value) -> Result<usize> {
    v.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .context("Invalid glTF index or offset")
}

fn data_len(v: &Value) -> Result<u64> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let (meta, data) = v
        .as_str()
        .and_then(|s| s.strip_prefix("data:"))
        .and_then(|s| s.split_once(','))
        .context("GLB contains an external URI")?;
    ensure!(meta.ends_with(";base64"), "Unsupported GLB data URI");
    Ok(STANDARD
        .decode(data)
        .context("Invalid base64 data URI")?
        .len() as u64)
}
