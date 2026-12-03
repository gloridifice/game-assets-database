use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufReader, Read, Write},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;
use zip::ZipArchive;

use crate::{cover::Cover, imports::portable_path, store::License};

pub(super) const MANIFEST: &str = "catalog-share.json";
pub(super) const FORMAT: &str = "asset-atlas-catalog-share";
pub(super) const MAX_MANIFEST: u64 = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("Unsupported catalog share version: {0}")]
pub(super) struct UnsupportedVersion(pub u32);

#[derive(Debug, thiserror::Error)]
#[error("Missing required file: {0}")]
pub(super) struct MissingFile(pub String);

#[derive(Serialize, Deserialize)]
pub(super) struct Manifest {
    pub format: String,
    pub version: u32,
    pub package_id: UuidText,
    pub collections: Vec<Collection>,
    pub assets: Vec<Asset>,
    pub tags: Vec<Tag>,
    pub covers: Vec<CoverEntry>,
    pub files: Vec<Original>,
    pub asset_files: Vec<AssetFile>,
    pub memberships: Vec<(i64, i64)>,
    pub asset_tags: Vec<(i64, String, String)>,
    pub collection_tags: Vec<(i64, String)>,
    pub relations: Vec<(i64, i64, String, String)>,
}

// UUID is stored in canonical text form in SQLite. The uuid crate is also used by
// code that does not need its serde feature.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct UuidText(pub String);

#[derive(Serialize, Deserialize)]
pub(super) struct Collection {
    pub id: i64,
    pub name: String,
    pub license: Option<License>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Asset {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub format: String,
    pub size_bytes: i64,
    pub rating: i64,
    pub favorite: bool,
    pub metadata: Value,
    pub created_at: String,
    pub updated_at: String,
    pub location: Option<Location>,
    pub project_file: Option<String>,
    pub project_path: Option<String>,
    pub unity_target: Option<String>,
    pub preview: Option<Preview>,
    pub license: Option<License>,
    pub license_source: Option<i64>,
    pub archive_members: Vec<(i64, String, String, i64, i64)>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Location {
    File(String),
    Directory(String),
    Material(String),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Preview {
    Thumbnail(i64),
    External(String),
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Tag {
    pub name: String,
    pub color: String,
    pub description: String,
    pub aliases: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct CoverEntry {
    pub id: i64,
    pub collection: i64,
    pub position: i64,
    pub name: String,
    pub mime: String,
    pub entry: String,
    pub size: u64,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Original {
    pub id: i64,
    pub entry: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct AssetFile {
    pub asset: i64,
    pub file: i64,
    pub role: String,
}

pub(super) const LOCAL_KEYS: &[&str] = &[
    "root_id",
    "project_path",
    "project_file",
    "unity_target",
    "directory",
    "metadata_error",
    "asset_count",
    "indexed_name",
    "indexed_kind",
    "parser_version",
    "modified",
];

pub(super) fn group(path: &str) -> Option<(&str, &str)> {
    let path = path.strip_prefix("files/")?;
    let (id, rest) = path.split_once('/').unwrap_or((path, ""));
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit())).then_some((id, rest))
}

pub(super) fn external(url: &str) -> bool {
    url.parse::<axum::http::Uri>().ok().is_some_and(|uri| {
        matches!(uri.scheme_str(), Some("http" | "https")) && uri.authority().is_some()
    })
}

fn unique<T: Eq + std::hash::Hash>(
    iter: impl IntoIterator<Item = T>,
    what: &str,
) -> Result<HashSet<T>> {
    let mut set = HashSet::new();
    for value in iter {
        ensure!(set.insert(value), "Duplicate {what}");
    }
    Ok(set)
}

impl Manifest {
    pub(super) fn counts(&self) -> Value {
        json!({"collections":self.collections.len(),"assets":self.assets.len(),"tags":self.tags.len(),
               "aliases":self.tags.iter().map(|t| t.aliases.len()).sum::<usize>(), "covers":self.covers.len(),
               "files":self.files.len(),"memberships":self.memberships.len(),"relationships":self.relations.len()})
    }

    pub(super) fn verify(&self) -> Result<()> {
        ensure!(self.format == FORMAT, "Not an Asset Atlas catalog share");
        if self.version != 1 {
            return Err(UnsupportedVersion(self.version).into());
        }
        ensure!(
            Uuid::parse_str(&self.package_id.0)?.to_string() == self.package_id.0,
            "Invalid package ID"
        );
        let assets = unique(self.assets.iter().map(|a| a.id), "asset ID")?;
        let collections = unique(self.collections.iter().map(|c| c.id), "collection ID")?;
        let files = unique(self.files.iter().map(|f| f.id), "original ID")?;
        let covers = unique(self.covers.iter().map(|c| c.id), "cover ID")?;
        ensure!(
            assets
                .iter()
                .chain(&collections)
                .chain(&files)
                .chain(&covers)
                .all(|id| *id > 0),
            "Invalid package ID reference"
        );
        unique(
            self.collections.iter().map(|c| c.name.to_ascii_lowercase()),
            "collection name",
        )?;
        let tags = unique(self.tags.iter().map(|t| t.name.as_str()), "tag name")?;
        unique(
            self.tags
                .iter()
                .flat_map(|t| std::iter::once(&t.name).chain(&t.aliases))
                .map(|n| n.to_ascii_lowercase()),
            "tag name or alias",
        )?;
        ensure!(
            self.collections.iter().all(|c| !c.name.trim().is_empty())
                && self
                    .tags
                    .iter()
                    .flat_map(|t| std::iter::once(&t.name).chain(&t.aliases))
                    .all(|n| !n.trim().is_empty()),
            "Empty collection, tag or alias name"
        );
        for license in self
            .collections
            .iter()
            .filter_map(|c| c.license.as_ref())
            .chain(self.assets.iter().filter_map(|a| a.license.as_ref()))
        {
            license.normalized(true)?;
        }
        let members = unique(self.memberships.iter().copied(), "membership")?;
        let entries = unique(
            self.files.iter().map(|f| f.entry.as_str()),
            "original entry",
        )?;
        let verify_path = |p: &str| -> Result<()> {
            portable_path(p)?;
            ensure!(group(p).is_some(), "Invalid original path: {p}");
            Ok(())
        };
        for f in &self.files {
            verify_path(&f.entry)?;
            ensure!(
                group(&f.entry).is_some_and(|(_, rest)| !rest.is_empty())
                    && f.size <= i64::MAX as u64,
                "Invalid original: {}",
                f.entry
            );
        }
        for a in &self.assets {
            ensure!(
                !a.name.trim().is_empty()
                    && !a.kind.is_empty()
                    && a.size_bytes >= 0
                    && (0..=5).contains(&a.rating)
                    && a.metadata.is_object(),
                "Invalid asset: {}",
                a.id
            );
            ensure!(
                a.license_source
                    .is_none_or(|id| members.contains(&(id, a.id))),
                "Invalid license source on asset {}",
                a.id
            );
            match &a.location {
                Some(Location::File(p)) => ensure!(
                    entries.contains(p.as_str()),
                    "Missing primary original: {p}"
                ),
                Some(Location::Directory(p) | Location::Material(p)) => verify_path(p)?,
                None => {}
            }
            for p in [&a.project_file, &a.project_path, &a.unity_target]
                .into_iter()
                .flatten()
            {
                verify_path(p)?;
            }
            match &a.preview {
                Some(Preview::Thumbnail(id)) => {
                    ensure!(assets.contains(id), "Unknown thumbnail asset: {id}")
                }
                Some(Preview::External(url)) => {
                    ensure!(external(url), "Invalid external preview URL")
                }
                None => {}
            }
            unique(
                a.archive_members.iter().map(|v| v.0),
                "archive member ordinal",
            )?;
        }
        for c in &self.covers {
            let ext = match c.mime.as_str() {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                _ => anyhow::bail!("Unsupported cover format"),
            };
            ensure!(
                collections.contains(&c.collection)
                    && c.position >= 0
                    && c.entry == format!("covers/{}.{ext}", c.id)
                    && c.size <= crate::cover::MAX_BYTES as u64,
                "Invalid cover: {}",
                c.id
            );
        }
        for (c, a) in &members {
            ensure!(
                collections.contains(c) && assets.contains(a),
                "Unknown collection or asset in membership"
            );
        }
        for (a, tag, _) in unique(&self.asset_tags, "asset tag")? {
            ensure!(
                assets.contains(a) && tags.contains(tag.as_str()),
                "Unknown asset or tag"
            );
        }
        for (c, tag) in unique(&self.collection_tags, "collection tag")? {
            ensure!(
                collections.contains(c) && tags.contains(tag.as_str()),
                "Unknown collection or tag"
            );
        }
        for (source, target, _, _) in unique(&self.relations, "relationship")? {
            ensure!(
                assets.contains(source) && assets.contains(target),
                "Unknown asset in relationship"
            );
        }
        for f in &self.asset_files {
            ensure!(
                assets.contains(&f.asset) && files.contains(&f.file) && !f.role.is_empty(),
                "Unknown asset or file in file role"
            );
        }
        unique(
            self.asset_files.iter().map(|f| (f.asset, f.file, &f.role)),
            "file role",
        )?;
        verify_entry_names(
            self.files
                .iter()
                .map(|f| f.entry.as_str())
                .chain(self.covers.iter().map(|c| c.entry.as_str())),
        )?;
        Ok(())
    }
}

fn verify_entry_names<'a>(entries: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut names = HashMap::new();
    for entry in entries {
        portable_path(entry)?;
        ensure!(
            names.insert(entry.to_lowercase(), (entry, false)).is_none(),
            "Conflicting ZIP entry: {entry}"
        );
        for (index, _) in entry.match_indices('/') {
            let name = &entry[..index];
            let previous = names.entry(name.to_lowercase()).or_insert((name, true));
            ensure!(
                *previous == (name, true),
                "Conflicting ZIP directory: {name}"
            );
        }
    }
    Ok(())
}

pub(super) fn unpack(zip: &Path, stage: &Path, progress: impl Fn(u64, u64)) -> Result<Manifest> {
    let mut archive =
        ZipArchive::new(BufReader::new(File::open(zip)?)).context("Invalid ZIP archive")?;
    let mut names = HashMap::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let name = std::str::from_utf8(entry.name_raw())?;
        portable_path(name)?;
        ensure!(
            entry.is_file()
                && entry
                    .unix_mode()
                    .is_none_or(|m| matches!(m & 0o170000, 0 | 0o100000)),
            "Not a regular ZIP member: {name}"
        );
        ensure!(
            names.insert(name.to_owned(), i).is_none(),
            "Duplicate ZIP member: {name}"
        );
    }
    verify_entry_names(names.keys().map(String::as_str))?;
    let mut bytes = Vec::new();
    let entry = archive.by_index(
        *names
            .get(MANIFEST)
            .ok_or_else(|| MissingFile(MANIFEST.into()))?,
    )?;
    entry.take(MAX_MANIFEST + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_MANIFEST,
        "Catalog share manifest exceeds 64 MiB"
    );
    // Read the header first so an unsupported version has a useful error even
    // when it uses a different manifest structure.
    #[derive(Deserialize)]
    struct Header {
        format: String,
        version: u32,
    }
    let header: Header =
        serde_json::from_slice(&bytes).context("Invalid catalog share manifest")?;
    ensure!(header.format == FORMAT, "Not an Asset Atlas catalog share");
    if header.version != 1 {
        return Err(UnsupportedVersion(header.version).into());
    }
    let mut manifest: Manifest =
        serde_json::from_slice(&bytes).context("Invalid catalog share manifest")?;
    drop(bytes);
    manifest.verify()?;
    let mut checksums = HashMap::new();
    let mut buffer = vec![0; 128 * 1024];
    let declared = manifest
        .files
        .iter()
        .map(|f| (f.entry.as_str(), f.size, None))
        .chain(
            manifest
                .covers
                .iter()
                .map(|c| (c.entry.as_str(), c.size, Some(c))),
        );
    let total = (manifest.files.len() + manifest.covers.len()) as u64;
    progress(0, total);
    for (n, (name, expected, cover)) in declared.enumerate() {
        let mut entry =
            archive.by_index(*names.get(name).ok_or_else(|| MissingFile(name.into()))?)?;
        ensure!(entry.size() == expected, "Size mismatch for {name}");
        let destination = if cover.is_some() {
            stage.join(name)
        } else {
            stage.join("originals").join(name)
        };
        fs::create_dir_all(destination.parent().context("Invalid ZIP destination")?)?;
        let mut output = File::create(destination)?;
        if let Some(c) = cover {
            let validated = Cover::read(c.name.clone(), &mut entry)
                .with_context(|| format!("Invalid cover: {}", c.name))?;
            ensure!(
                validated.mime == c.mime && validated.bytes.len() as u64 == expected,
                "Cover type or size mismatch: {name}"
            );
            output.write_all(&validated.bytes)?;
        } else {
            let mut reader = entry.take(expected + 1);
            let mut hash = blake3::Hasher::new();
            let mut size = 0;
            loop {
                let n = reader
                    .read(&mut buffer)
                    .with_context(|| format!("Cannot extract {name}"))?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                hash.update(&buffer[..n]);
                output.write_all(&buffer[..n])?;
            }
            ensure!(size == expected, "Size mismatch for {name}");
            checksums.insert(name.to_owned(), hash.finalize().to_hex().to_string());
        }
        progress(n as u64 + 1, total);
    }
    ensure!(
        names.len() as u64 == total + 1,
        "ZIP contains undeclared entries"
    );
    for original in &mut manifest.files {
        let measured = checksums
            .remove(&original.entry)
            .context("Missing verified checksum")?;
        ensure!(
            original.checksum.is_empty() || original.checksum == measured,
            "Original checksum mismatch: {}",
            original.entry
        );
        original.checksum = measured;
    }
    fs::create_dir_all(stage.join("originals"))?;
    Ok(manifest)
}
