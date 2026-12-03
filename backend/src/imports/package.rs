mod export;
pub(crate) use export::{asset_zip, download_model_zip, download_zip};

use super::*;
use std::{
    collections::HashSet,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom, Write},
};
use zip::{ZipArchive, read::ZipFile};

use crate::indexer::DEFAULT_MANIFEST;
pub const MAX_ZIP_BYTES: u64 = 128 * 1024 * 1024;
const MAX_MANIFEST: u64 = 1024 * 1024;
const MAX_EXPANDED: u64 = 512 * 1024 * 1024;
const MAX_FILE: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    license: Option<License>,
    version: Option<u32>,
    name: String,
    #[serde(default)]
    collection_tags: Vec<String>,
    #[serde(default)]
    covers: Vec<String>,
    assets: Vec<ListedAsset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListedAsset {
    license: Option<License>,
    path: String,
    #[serde(default)]
    tags: Vec<String>,
}

/// Archive names and manifest references use the same portable syntax, even on Unix.
/// Reject ambiguous Windows aliases before using a name for filesystem construction.
pub(crate) fn relative(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && name.len() <= 1024,
        "Invalid relative path length"
    );
    ensure!(
        Path::new(name)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_))),
        "Expected a package-relative file: {name}"
    );
    for part in name.split('/') {
        let stem = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        ensure!(
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !device
                && !part
                    .chars()
                    .any(|c| c.is_control() || "\\:*?\"<>|".contains(c)),
            "Invalid package-relative file path: {name}"
        );
    }
    Ok(())
}

impl Manifest {
    fn read(reader: impl Read, manifest: &str) -> Result<Self> {
        let mut bytes = Vec::new();
        reader.take(MAX_MANIFEST + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_MANIFEST, "Manifest exceeds 1 MiB");
        let m: Self = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
            .with_context(|| format!("Invalid manifest {manifest}"))?;
        ensure!(m.version.unwrap_or(1) == 1, "Unsupported manifest version");
        name_target(m.name.clone())?;
        validate_tags(&m.collection_tags)?;
        if let Some(l) = &m.license {
            l.normalized(true)?;
        }
        ensure!(
            m.assets.len() <= MAX_MEMBERS && m.covers.len() <= MAX_COVERS,
            "Too many assets or covers"
        );
        let mut seen = HashSet::new();
        for asset in &m.assets {
            relative(&asset.path)?;
            ensure!(
                !asset.path.eq_ignore_ascii_case(manifest),
                "Manifest cannot be an asset"
            );
            ensure!(
                seen.insert(asset.path.to_lowercase()),
                "Duplicate asset path: {}",
                asset.path
            );
            validate_tags(&asset.tags)?;
            if let Some(l) = &asset.license {
                l.normalized(true)?;
            }
        }
        for path in &m.covers {
            relative(path)?;
        }
        Ok(m)
    }

    fn plan(
        self,
        base: &Path,
        identity: &Path,
        snapshot: bool,
        paths: Vec<PathBuf>,
        covers: Vec<Cover>,
    ) -> Plan {
        Plan {
            target: CollectionTarget::Name(self.name),
            tags: self.collection_tags,
            license: self.license,
            members: Members::Package {
                base: base.to_owned(),
                identity: identity.to_owned(),
                snapshot,
                entries: self
                    .assets
                    .into_iter()
                    .zip(paths)
                    .map(|(entry, path)| {
                        (
                            path,
                            MemberTerms {
                                tags: entry.tags,
                                license: entry.license,
                            },
                        )
                    })
                    .collect(),
            },
            covers,
        }
    }
}

fn inside(root: &Path, name: &str, data_dir: &Path) -> Result<PathBuf> {
    let p = root
        .join(name)
        .canonicalize()
        .with_context(|| format!("Cannot open package file: {name}"))?;
    ensure!(
        p.starts_with(root) && !p.starts_with(data_dir) && p.is_file(),
        "Not a regular file inside the package: {name}"
    );
    Ok(p)
}

fn folder(root: &Path, manifest: &str, data_dir: &Path) -> Result<Plan> {
    let meta = inside(root, manifest, data_dir)?;
    let m = Manifest::read(File::open(&meta)?, manifest)?;
    let mut paths = Vec::with_capacity(m.assets.len());
    for asset in &m.assets {
        let path = inside(root, &asset.path, data_dir)?;
        ensure!(path != meta, "Manifest cannot be an asset");
        paths.push(path);
    }
    let (mut covers, mut bytes) = (Vec::new(), 0);
    for name in &m.covers {
        let cover = read_cover(&inside(root, name, data_dir)?)?;
        push_cover(&mut covers, &mut bytes, cover)?;
    }
    Ok(m.plan(root, &meta, false, paths, covers))
}

type Archive = ZipArchive<BufReader<File>>;

/// The ZIP reader allocates its entry table when opening the archive, not at by_name().
/// Accept standard single-disk ZIPs and cap their declared entry count before opening.
/// ZIP64 is unnecessary at our size/count limits. Comparing the count also catches
/// exact duplicate entry names (the library would silently collapse them).
fn open_archive(mut input: File) -> Result<Archive> {
    let len = input.metadata()?.len();
    ensure!(len <= MAX_ZIP_BYTES, "ZIP exceeds 128 MiB");
    const EOCD: usize = 22;
    let count = len.min((EOCD + u16::MAX as usize + 20) as u64) as usize;
    input.seek(SeekFrom::End(-(count as i64)))?;
    let mut tail = vec![0; count];
    input.read_exact(&mut tail)?;
    let at = tail
        .windows(EOCD)
        .enumerate()
        .rev()
        .find_map(|(i, w)| {
            let comment = u16::from_le_bytes([w[20], w[21]]) as usize;
            (w.starts_with(b"PK\x05\x06") && i + EOCD + comment == tail.len()).then_some(i)
        })
        .context("Missing ZIP end-of-directory record")?;
    let end = &tail[at..];
    let le = |i| u16::from_le_bytes([end[i], end[i + 1]]);
    ensure!(
        le(4) == 0 && le(6) == 0 && le(8) == le(10),
        "Expected a single-disk ZIP"
    );
    ensure!(
        at < 20 || !tail[at - 20..].starts_with(b"PK\x06\x07"),
        "ZIP64 packages are not supported"
    );
    let entries = usize::from(le(10));
    ensure!(entries <= 8192, "Too many ZIP entries");
    let zip = ZipArchive::new(BufReader::new(input)).context("Invalid ZIP")?;
    ensure!(
        zip.len() == entries,
        "Duplicate or inconsistent ZIP entries"
    );
    Ok(zip)
}

fn entry<'a>(zip: &'a mut Archive, name: &str, limit: u64) -> Result<ZipFile<'a, BufReader<File>>> {
    // Accept legacy Windows ZIP separators, but never use the raw archive name as a path.
    let windows = name.replace('/', "\\");
    let alternate = (windows != name)
        .then(|| zip.index_for_name(&windows))
        .flatten();
    let index = match (zip.index_for_name(name), alternate) {
        (Some(_), Some(_)) => bail!("Ambiguous ZIP entry: {name}"),
        (Some(i), None) | (None, Some(i)) => i,
        _ => bail!("Missing ZIP entry: {name}"),
    };
    let f = zip
        .by_index(index)
        .with_context(|| format!("ZIP entry: {name}"))?;
    ensure!(
        f.is_file() && matches!(f.unix_mode().unwrap_or(0) & 0o170000, 0 | 0o100000),
        "Not a regular ZIP entry: {name}"
    );
    ensure!(f.size() <= limit, "ZIP entry exceeds size limit: {name}");
    Ok(f)
}

fn archive(source: &Path, manifest: &str, data_dir: &Path) -> Result<Plan> {
    let mut zip = open_archive(File::open(source)?)?;
    let m = Manifest::read(entry(&mut zip, manifest, MAX_MANIFEST)?, manifest)?;
    let (mut covers, mut bytes) = (Vec::new(), 0);
    for path in &m.covers {
        let f = entry(&mut zip, path, crate::cover::MAX_BYTES as u64)?;
        let name = path.rsplit('/').next().unwrap().to_owned();
        push_cover(
            &mut covers,
            &mut bytes,
            Cover::read(name, f).with_context(|| format!("Cover {path}"))?,
        )?;
    }
    if m.assets.is_empty() {
        return Ok(m.plan(source, source, true, vec![], covers));
    }

    // Never extract an entire archive. Publish only complete, immutable file trees.
    // Fingerprint selected names and content, not container timestamps, covers or tags.
    let home = data_dir.join("uploads").join("packages");
    fs::create_dir_all(&home)?;
    ensure!(
        home.canonicalize()? == home,
        "Package storage resolves to another location"
    );
    let stage = tempfile::tempdir_in(&home)?;
    let mut hash = blake3::Hasher::new();
    let mut remaining = MAX_EXPANDED - bytes as u64;
    let mut names: Vec<_> = m.assets.iter().map(|a| &a.path).collect();
    names.sort();
    let mut buf = vec![0u8; 64 * 1024];
    for name in names {
        let f = entry(&mut zip, name, remaining.min(MAX_FILE))?;
        let size = f.size();
        let mut f = f.take(size + 1);
        let out = stage.path().join(name);
        fs::create_dir_all(out.parent().context("Missing entry parent")?)?;
        let mut out = File::create_new(&out).with_context(|| format!("Cannot stage {name}"))?;
        hash.update(&(name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update(&size.to_le_bytes());
        let mut count = 0;
        loop {
            let n = f
                .read(&mut buf)
                .with_context(|| format!("Read ZIP entry {name}"))?;
            if n == 0 {
                break;
            }
            count += n as u64;
            ensure!(count <= size, "ZIP size mismatch: {name}");
            out.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
        }
        ensure!(count == size, "Truncated ZIP entry: {name}");
        remaining -= count;
    }
    let dest = home.join(hash.finalize().to_hex().as_str());
    if let Err(err) = fs::rename(stage.path(), &dest) {
        // A repeat or concurrent import may already have published this exact tree.
        if !dest.is_dir() {
            return Err(err.into());
        }
    }
    let published = dest.canonicalize()?;
    ensure!(
        published == dest,
        "Package storage resolves to another location"
    );
    let paths = m
        .assets
        .iter()
        .map(|a| {
            let path = dest
                .join(&a.path)
                .canonicalize()
                .with_context(|| format!("Stored package member is missing: {}", a.path))?;
            ensure!(
                path.starts_with(&published) && path.is_file(),
                "Invalid stored package member: {}",
                a.path
            );
            Ok(path)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(m.plan(&published, &published, true, paths, covers))
}

/// Both transports run the same preflight and the same transactional metadata merge.
pub async fn import_package(
    state: &AppState,
    source: PathBuf,
    manifest: Option<String>,
) -> Result<Value> {
    let data_dir = state.data_dir.canonicalize()?;
    let plan = tokio::task::spawn_blocking(move || {
        let manifest = manifest.as_deref().unwrap_or(DEFAULT_MANIFEST);
        relative(manifest)?;
        let source = source.canonicalize()?;
        if source.is_dir() {
            folder(&source, manifest, &data_dir)
        } else {
            archive(&source, manifest, &data_dir)
        }
    })
    .await??;
    commit_plan(state, plan).await
}
