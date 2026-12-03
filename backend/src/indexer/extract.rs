use anyhow::{Context, Result};
use image::ImageDecoder;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub(super) struct Detected {
    pub kind: String,
    pub format: String,
    pub name: String,
    pub metadata: Value,
    pub dependencies: Vec<(PathBuf, &'static str)>,
    pub entries: Vec<ArchiveEntry>,
}

pub(super) struct ArchiveEntry {
    pub path: String,
    pub kind: &'static str,
    pub size: i64,
    pub compressed: i64,
}

fn zip_entries(path: &Path, info: &mut Detected) -> Result<()> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))?;
    let mut files = 0u64;
    let mut bytes = 0u64;
    for index in 0..archive.len() {
        let item = archive.by_index_raw(index)?;
        let path = item.name().replace('\\', "/");
        let kind = if item.is_dir() {
            "directory"
        } else {
            files += 1;
            bytes = bytes.saturating_add(item.size());
            file_type(
                &Path::new(&path)
                    .extension()
                    .and_then(|x| x.to_str())
                    .unwrap_or_default()
                    .to_lowercase(),
            )
        };
        info.entries.push(ArchiveEntry {
            path,
            kind,
            size: item.size() as i64,
            compressed: item.compressed_size() as i64,
        });
    }
    info.metadata["archive_files"] = json!(files);
    info.metadata["uncompressed_bytes"] = json!(bytes);
    Ok(())
}

fn unity_ids(path: &Path, info: &mut Detected) -> Result<()> {
    let text = text_prefix(path)?;
    let guid = |s: &str| {
        s.trim_start()
            .get(..32)
            .filter(|g| g.bytes().all(|b| b.is_ascii_hexdigit()) && !g.bytes().all(|b| b == b'0'))
            .map(str::to_ascii_lowercase)
    };
    if info.format == "meta" {
        if let Some(id) = text
            .lines()
            .find_map(|l| l.strip_prefix("guid:").and_then(guid))
        {
            info.metadata["unity_guid"] = json!(id);
            info.metadata["unity_target"] = json!(local_path(&path.with_extension("")));
        }
    } else if text.starts_with("%YAML") || text.starts_with("--- !u!") {
        let ids: std::collections::BTreeSet<_> = text
            .match_indices("guid:")
            .filter_map(|(start, _)| guid(&text[start + 5..]))
            .collect();
        if !ids.is_empty() {
            info.metadata["unity_references"] = json!(ids);
        }
    }
    Ok(())
}

pub(crate) fn local_path(path: &Path) -> String {
    // Windows canonicalization adds a verbatim prefix. Keep a conventional absolute path in the API.
    let value = path.to_string_lossy();
    if let Some(rest) = value.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        value.strip_prefix(r"\\?\").unwrap_or(&value).to_owned()
    }
}

pub(crate) fn modified(metadata: &fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos().min(i64::MAX as u128) as i64)
}

pub(super) fn lexical_path(source: &Path) -> PathBuf {
    let mut path = PathBuf::new();
    for part in source.components() {
        match part {
            std::path::Component::ParentDir => {
                path.pop();
            }
            std::path::Component::CurDir => {}
            _ => path.push(part.as_os_str()),
        }
    }
    path
}

fn file_type(extension: &str) -> &'static str {
    match extension {
        "glb" | "gltf" | "obj" | "fbx" | "blend" | "dae" | "stl" | "ply" | "usd" | "usdz" => {
            "model"
        }
        "png" | "jpg" | "jpeg" | "webp" | "tga" | "tif" | "tiff" | "exr" | "hdr" | "dds"
        | "ktx" | "ktx2" | "bmp" | "gif" | "avif" | "svg" => "texture",
        "mat" | "mtl" | "sbs" | "sbsar" | "material" | "tres" | "materiallibrary" => "material",
        "ogg" | "wav" | "mp3" | "flac" | "m4a" | "opus" | "aif" | "aiff" => "audio",
        "glsl" | "hlsl" | "hlsli" | "wgsl" | "gdshader" | "shader" | "shadergraph" | "vert"
        | "frag" | "comp" | "compute" => "shader",
        "tscn" | "scn" | "unity" | "prefab" | "umap" | "scene" => "scene",
        "anim" | "animation" | "bvh" => "animation",
        "zip" | "7z" | "rar" | "unitypackage" | "pak" | "pck" | "tar" | "tgz" => "package",
        _ => "generic",
    }
}

fn text_prefix(path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn quoted_after<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = line.split_once(key)?;
    rest.trim_start()
        .strip_prefix('"')?
        .split_once('"')
        .map(|(value, _)| value)
}

fn godot_project(path: &Path, info: &mut Detected) -> Result<()> {
    let text = text_prefix(path)?;
    info.metadata["engine"] = json!("godot");
    for line in text.lines().map(str::trim) {
        if let Some(name) = quoted_after(line, "config/name=") {
            info.name = name.to_owned();
        } else if let Some(version) = quoted_after(line, "config/features=PackedStringArray(") {
            info.metadata["engine_version"] = json!(version);
        }
    }
    Ok(())
}

fn gltf_json(path: &Path, format: &str) -> Result<Value> {
    let mut reader = BufReader::new(File::open(path)?);
    if format == "gltf" {
        return Ok(serde_json::from_reader(reader)?);
    }
    let mut header = [0u8; 20];
    reader.read_exact(&mut header)?;
    anyhow::ensure!(
        &header[..4] == b"glTF" && &header[16..20] == b"JSON",
        "Invalid GLB header"
    );
    let length = u32::from_le_bytes(header[12..16].try_into().unwrap());
    Ok(serde_json::from_reader(reader.take(u64::from(length)))?)
}

fn decode_uri(uri: &str) -> Option<String> {
    if uri.starts_with('/') || uri.contains(':') {
        return None;
    }
    let bytes = uri.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            result.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            result.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(result).ok()
}

fn gltf(path: &Path, info: &mut Detected) -> Result<()> {
    let data = gltf_json(path, &info.format)?;
    let base = path.parent().unwrap_or(path);
    let meshes = data["meshes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut vertices = 0u64;
    let mut triangles = 0u64;
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for primitive in meshes
        .iter()
        .filter_map(|m| m["primitives"].as_array())
        .flatten()
    {
        let count = |idx: &Value| {
            idx.as_u64()
                .and_then(|i| data["accessors"][i as usize]["count"].as_u64())
                .unwrap_or(0)
        };
        let vertex_count = count(&primitive["attributes"]["POSITION"]);
        vertices += vertex_count;
        if let Some(position) = primitive["attributes"]["POSITION"].as_u64() {
            let acc = &data["accessors"][position as usize];
            for axis in 0..3 {
                if let (Some(lo), Some(hi)) = (acc["min"][axis].as_f64(), acc["max"][axis].as_f64())
                {
                    low[axis] = low[axis].min(lo);
                    high[axis] = high[axis].max(hi);
                }
            }
        }
        let index_count = if primitive["indices"].is_u64() {
            count(&primitive["indices"])
        } else {
            vertex_count
        };
        triangles += match primitive["mode"].as_u64().unwrap_or(4) {
            4 => index_count / 3,
            5 | 6 => index_count.saturating_sub(2),
            _ => 0,
        };
    }
    info.metadata["meshes"] = json!(meshes.len());
    info.metadata["vertices"] = json!(vertices);
    info.metadata["triangles"] = json!(triangles);
    if low.iter().all(|x| x.is_finite()) {
        info.metadata["mesh_local_bounds"] = json!({"min":low,"max":high});
    }
    info.metadata["materials"] = json!(data["materials"].as_array().map_or(0, Vec::len));
    info.metadata["animations"] = json!(data["animations"].as_array().map_or(0, Vec::len));
    for (key, relation) in [("buffers", "depends_on"), ("images", "uses_texture")] {
        for item in data[key].as_array().into_iter().flatten() {
            if let Some(uri) = item["uri"].as_str().and_then(decode_uri) {
                info.dependencies.push((base.join(uri), relation));
            }
        }
    }
    Ok(())
}

fn obj(path: &Path, info: &mut Detected) -> Result<()> {
    let reader = BufReader::new(File::open(path)?);
    let (mut vertices, mut faces, mut triangles, mut objects) = (0u64, 0u64, 0u64, 0u64);
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for line in reader.lines() {
        let line = line?;
        let mut words = line.split_whitespace();
        match words.next() {
            Some("v") => {
                vertices += 1;
                for axis in 0..3 {
                    if let Some(v) = words
                        .next()
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|v| v.is_finite())
                    {
                        low[axis] = low[axis].min(v);
                        high[axis] = high[axis].max(v);
                    }
                }
            }
            Some("f") => {
                faces += 1;
                triangles += words
                    .take_while(|w| !w.starts_with('#'))
                    .count()
                    .saturating_sub(2) as u64;
            }
            Some("o") => objects += 1,
            Some("mtllib") => {
                let value = line
                    .trim_start()
                    .strip_prefix("mtllib")
                    .unwrap_or_default()
                    .trim();
                if !value.is_empty() {
                    info.dependencies
                        .push((path.parent().unwrap_or(path).join(value), "uses_material"));
                }
            }
            _ => {}
        }
    }
    info.metadata["vertices"] = json!(vertices);
    info.metadata["faces"] = json!(faces);
    info.metadata["triangles"] = json!(triangles);
    info.metadata["meshes"] = json!(if objects == 0 && faces > 0 {
        1
    } else {
        objects
    });
    if low.iter().all(|v| v.is_finite()) {
        info.metadata["mesh_local_bounds"] = json!({"min":low,"max":high});
    }
    Ok(())
}

fn wav_duration(path: &Path) -> Result<Option<f64>> {
    let mut file = BufReader::new(File::open(path)?);
    let mut riff = [0; 12];
    file.read_exact(&mut riff)?;
    if &riff[..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Ok(None);
    }
    let mut rate = 0;
    let mut header = [0u8; 8];
    while file.read_exact(&mut header).is_ok() {
        let n = u32::from_le_bytes(header[4..].try_into().unwrap());
        let end = file.stream_position()? + u64::from(n) + u64::from(n % 2);
        if &header[..4] == b"fmt " && n >= 16 {
            let mut fmt = [0; 16];
            file.read_exact(&mut fmt)?;
            rate = u32::from_le_bytes(fmt[8..12].try_into().unwrap());
        } else if &header[..4] == b"data" && rate > 0 {
            return Ok(Some(f64::from(n) / f64::from(rate)));
        }
        file.seek(SeekFrom::Start(end))?;
    }
    Ok(None)
}

pub(super) fn detect(path: &Path, project_dir: Option<&Path>) -> Detected {
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let is_unity = path.is_dir();
    let is_godot = path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("project.godot"));
    let project = is_unity || is_godot || extension == "uproject";
    let mut info = Detected {
        kind: if project {
            "project"
        } else {
            file_type(&extension)
        }
        .into(),
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        format: if is_unity { "unity".into() } else { extension },
        metadata: json!({}),
        dependencies: Vec::new(),
        entries: Vec::new(),
    };
    let result = (|| -> Result<()> {
        if project {
            let base = if is_unity {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            info.name = base
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            info.metadata["project_path"] = json!(local_path(base));
            if is_godot {
                return godot_project(path, &mut info);
            }
            if is_unity {
                info.metadata["engine"] = json!("unity");
                for config in [
                    "ProjectSettings/ProjectVersion.txt",
                    "ProjectSettings/ProjectSettings.asset",
                    "Packages/manifest.json",
                ] {
                    if base.join(config).is_file() {
                        info.dependencies.push((base.join(config), "depends_on"));
                    }
                }
                if let Ok(version) = text_prefix(&base.join("ProjectSettings/ProjectVersion.txt")) {
                    if let Some(v) = version
                        .lines()
                        .find_map(|l| l.strip_prefix("m_EditorVersion: "))
                    {
                        info.metadata["engine_version"] = json!(v.trim());
                    }
                }
            } else {
                info.metadata["engine"] = json!("unreal");
                info.name = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let manifest: Value = serde_json::from_reader(File::open(path)?)?;
                if let Some(v) = manifest["EngineAssociation"].as_str() {
                    info.metadata["engine_version"] = json!(v);
                }
            }
        } else if info.kind == "texture" {
            let decoder = image::ImageReader::open(path)?
                .with_guessed_format()?
                .into_decoder()?;
            let (width, height) = decoder.dimensions();
            info.metadata["width"] = json!(width);
            info.metadata["height"] = json!(height);
            info.metadata["channels"] = json!(decoder.color_type().channel_count());
        } else if matches!(info.format.as_str(), "gltf" | "glb") {
            gltf(path, &mut info)?;
        } else if info.format == "obj" {
            obj(path, &mut info)?;
        } else if matches!(info.format.as_str(), "tscn" | "tres" | "mtl") {
            let text = text_prefix(path)?;
            let base = path.parent().unwrap_or(path);
            if info.format == "tres" {
                if let Some(resource_type) =
                    text.lines().next().and_then(|l| quoted_after(l, "type="))
                {
                    info.metadata["resource_type"] = json!(resource_type);
                    if resource_type.starts_with("Animation") {
                        info.kind = "animation".into();
                    } else if !resource_type.contains("Material") {
                        info.kind = "generic".into();
                    }
                }
            }
            for line in text.lines().map(str::trim) {
                if line.starts_with("[ext_resource ") {
                    if let Some(reference) = quoted_after(line, "path=") {
                        let path = if let Some(relative) = reference.strip_prefix("res://") {
                            project_dir.map(|dir| dir.join(relative))
                        } else if reference.contains("://") {
                            None
                        } else {
                            Some(base.join(reference))
                        };
                        if let Some(path) = path {
                            info.dependencies.push((path, "depends_on"));
                        }
                    }
                } else if let Some(name) = line.strip_prefix("map_Kd ") {
                    info.dependencies
                        .push((base.join(name.trim()), "uses_texture"));
                }
            }
        } else if info.format == "zip" {
            zip_entries(path, &mut info)?;
        } else if matches!(
            info.format.as_str(),
            "meta" | "unity" | "prefab" | "asset" | "mat" | "anim" | "controller"
        ) && project_dir.is_some_and(|p| p.join("ProjectSettings").is_dir())
        {
            unity_ids(path, &mut info)?;
        } else if info.format == "wav" {
            if let Some(duration) = wav_duration(path)? {
                info.metadata["duration"] = json!(duration);
            }
        }
        Ok(())
    })();
    // Metadata extraction is optional. A damaged or unsupported file still has a searchable record.
    if let Err(e) = result {
        info.metadata["metadata_error"] = json!(e.to_string());
    }
    info
}

pub(super) fn checksum(path: &Path) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(File::open(path).with_context(|| format!("Open {}", path.display()))?)?;
    Ok(hasher.finalize().to_hex().to_string())
}

pub(super) fn pbr_role(path: &Path) -> Option<(String, &'static str)> {
    let stem = path.file_stem()?.to_str()?;
    let lower = stem.to_lowercase();
    for (suffix, role) in [
        ("base_color", "albedo"),
        ("basecolor", "albedo"),
        ("albedo", "albedo"),
        ("diffuse", "albedo"),
        ("normalgl", "normal"),
        ("normaldx", "normal"),
        ("normal", "normal"),
        ("roughness", "roughness"),
        ("metallic", "metallic"),
        ("metalness", "metallic"),
        ("height", "height"),
        ("displacement", "height"),
        ("ambientocclusion", "occlusion"),
        ("occlusion", "occlusion"),
        ("ao", "occlusion"),
        ("orm", "orm"),
        ("emission", "emission"),
        ("emissive", "emission"),
    ] {
        if let Some(prefix) = lower.strip_suffix(suffix) {
            if let Some(base) = prefix
                .strip_suffix(['_', '-', '.', ' '])
                .filter(|s| !s.is_empty())
            {
                return Some((stem.get(..base.len())?.to_owned(), role));
            }
        }
    }
    None
}
