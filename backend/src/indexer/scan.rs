use super::{
    Indexer, Root,
    extract::{self, Detected, local_path},
    now,
};
use anyhow::{Result, ensure};
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde_json::json;
use sqlx::{Row, SqliteConnection};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

const PARSER_VERSION: i64 = 1;

pub(super) fn compile_ignores(patterns: &[String]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(Glob::new(pattern)?);
    }
    Ok(builder.build()?)
}
struct Entry {
    path: PathBuf,
    relative: String,
    size: i64,
    modified: i64,
    directory: bool,
}
pub(super) struct Inventory {
    entries: Vec<Entry>,
    projects: HashMap<PathBuf, PathBuf>,
    pub signature: String,
    errors: Vec<String>,
}
impl Inventory {
    pub(super) fn includes(&self, path: &Path) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.path == path && !entry.directory)
    }
}

pub(super) fn inventory(root: &Root, data_dir: &Path) -> Result<Inventory> {
    let store_path = PathBuf::from(local_path(data_dir));
    let derivatives = store_path.join(crate::model_glb::DIR);
    ensure!(
        !root.path.starts_with(&derivatives),
        "Model derivative storage is not an import source"
    );
    if !root.path.try_exists()? {
        return Ok(Inventory {
            entries: vec![],
            projects: HashMap::new(),
            signature: "missing".into(),
            errors: vec![],
        });
    }
    ensure!(
        Path::new(&local_path(&root.path.canonicalize()?)) == root.path,
        "Asset root now resolves to another location"
    );
    ensure!(
        !root.single || root.path.is_file(),
        "Single-file scan root is no longer a file"
    );
    if let Some(list) = &root.package_files {
        // A manifest root never walks the directory, including on watcher/manual rescans.
        let mut found = Vec::new();
        for relative in list {
            let rel = Path::new(relative);
            ensure!(
                !rel.as_os_str().is_empty()
                    && rel
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_))),
                "Invalid stored manifest path"
            );
            let path = root.path.join(rel);
            ensure!(
                !path.starts_with(&derivatives),
                "Model derivative storage is not an import source"
            );
            let canonical = match path.canonicalize() {
                Ok(p) => p,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            ensure!(
                Path::new(&local_path(&canonical)) == path,
                "Package member now resolves to another location: {relative}"
            );
            let metadata = canonical.metadata()?;
            ensure!(
                metadata.is_file(),
                "Package member is no longer a file: {relative}"
            );
            found.push(Entry {
                path: PathBuf::from(local_path(&canonical)),
                relative: relative.clone(),
                size: metadata.len() as i64,
                modified: extract::modified(&metadata),
                directory: false,
            });
        }
        return Ok(snapshot(found, HashMap::new(), vec![]));
    }
    let globs = compile_ignores(&root.ignores)?;
    let entries = WalkDir::new(&root.path)
        .follow_links(false)
        .max_depth(if root.recursive { usize::MAX } else { 1 })
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            let relative = e.path().strip_prefix(root.base()).unwrap_or(e.path());
            if matches!(
                name.as_ref(),
                ".git" | ".godot" | ".previews" | "node_modules" | "target" | "__pycache__"
            ) || name.starts_with(".asset-atlas-purge-")
                || name.ends_with(".tmp")
                || name.ends_with(".swp")
            {
                return false;
            }
            let unity_cache = matches!(name.as_ref(), "Library" | "Temp" | "Logs" | "obj")
                && e.path()
                    .parent()
                    .is_some_and(|p| p.join("ProjectSettings").is_dir());
            !unity_cache
                && !e.path_is_symlink()
                && e.path() != store_path
                && e.path() != derivatives
                && !globs.is_match(relative)
                && !globs.is_match(e.file_name())
        });
    let mut found = Vec::new();
    let mut projects = HashMap::new();
    let mut errors = Vec::new();
    for item in entries {
        let e = match item {
            Ok(e) => e,
            Err(error) => {
                errors.push(error.to_string());
                continue;
            }
        };
        let path = e.path();
        let is_dir = e.file_type().is_dir();
        if is_dir && !path.join("ProjectSettings").is_dir() {
            continue;
        }
        if !is_dir && !e.file_type().is_file() {
            continue;
        }
        let metadata = match e.metadata() {
            Ok(m) => m,
            Err(error) => {
                errors.push(error.to_string());
                continue;
            }
        };
        if is_dir {
            projects.insert(path.to_owned(), path.to_owned());
        } else if path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("project.godot"))
            || path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("uproject"))
        {
            projects.insert(path.parent().unwrap_or(path).to_owned(), path.to_owned());
        }
        let relative = path
            .strip_prefix(root.base())?
            .to_string_lossy()
            .replace('\\', "/");
        found.push(Entry {
            path: path.to_owned(),
            relative,
            size: if is_dir { 0 } else { metadata.len() as i64 },
            modified: extract::modified(&metadata),
            directory: is_dir,
        });
    }
    Ok(snapshot(found, projects, errors))
}

fn snapshot(
    mut found: Vec<Entry>,
    projects: HashMap<PathBuf, PathBuf>,
    errors: Vec<String>,
) -> Inventory {
    found.sort_by(|a, b| a.relative.cmp(&b.relative));
    let mut fingerprint = blake3::Hasher::new();
    fingerprint.update(&PARSER_VERSION.to_le_bytes());
    for file in &found {
        fingerprint.update(file.relative.as_bytes());
        fingerprint.update(&[0]);
        fingerprint.update(&file.size.to_le_bytes());
        fingerprint.update(&file.modified.to_le_bytes());
    }
    Inventory {
        entries: found,
        projects,
        signature: fingerprint.finalize().to_hex().to_string(),
        errors,
    }
}

#[derive(Default)]
pub(super) struct Stats {
    pub added: i64,
    pub updated: i64,
    pub skipped: i64,
    pub missing: i64,
    pub errors: Vec<String>,
}
struct Known {
    id: i64,
    size: i64,
    modified: i64,
    hash: String,
    missing: bool,
    path: String,
    project_file: Option<String>,
    parser_version: i64,
    active: bool,
}
struct Prepared {
    entry: Entry,
    info: Option<Detected>,
    hash: String,
    project: Option<PathBuf>,
    old: Option<i64>,
    preview: bool,
}

impl Indexer {
    pub(super) async fn run_scan(
        &self,
        id: &str,
        job: Option<&str>,
        explicit_files: bool,
    ) -> Result<Stats> {
        let row = sqlx::query("SELECT * FROM index_sources WHERE id=?")
            .bind(id)
            .fetch_one(self.pool())
            .await?;
        let root = Root::from_row(&row);
        if let Some(job) = job {
            let n=sqlx::query("UPDATE scan_jobs SET status='running' WHERE id=? AND status IN ('queued','running')").bind(job).execute(self.pool()).await?.rows_affected();
            ensure!(n > 0, "Job cancelled");
            sqlx::query("UPDATE scan_roots SET status='running' WHERE id=?")
                .bind(id)
                .execute(self.pool())
                .await?;
        }
        let input = root.clone();
        let data = self.data_dir.clone();
        let mut snapshot = tokio::task::spawn_blocking(move || inventory(&input, &data)).await??;
        let exclusions: HashSet<String> = sqlx::query_scalar("SELECT path FROM index_exclusions")
            .fetch_all(self.pool())
            .await?
            .into_iter()
            .collect();
        if !explicit_files {
            snapshot
                .entries
                .retain(|entry| !exclusions.contains(&super::path_key(&local_path(&entry.path))));
        }
        let known_rows=sqlx::query("SELECT f.*,a.id IN (SELECT id FROM active_assets) AS active,a.path,coalesce(json_extract(a.metadata,'$.parser_version'),0) AS parser_version,json_extract(a.metadata,'$.project_file') AS project_file FROM asset_files f JOIN assets a ON f.asset_id=a.id WHERE root_id=? AND role='primary'")
            .bind(id).fetch_all(self.pool()).await?;
        let mut known: HashMap<String, Known> = known_rows
            .into_iter()
            .map(|r| {
                (
                    r.get("relative_path"),
                    Known {
                        id: r.get("asset_id"),
                        size: r.get("size_bytes"),
                        modified: r.get("modified_at"),
                        hash: r.get("checksum"),
                        missing: r.get("missing"),
                        path: r.get("path"),
                        project_file: r.get("project_file"),
                        parser_version: r.get("parser_version"),
                        active: r.get("active"),
                    },
                )
            })
            .collect();
        let present: HashSet<&str> = snapshot
            .entries
            .iter()
            .map(|e| e.relative.as_str())
            .collect();
        let mut orphans: HashMap<String, Vec<(String, i64)>> = HashMap::new();
        let mut removed = Vec::new();
        let selection = root
            .package_files
            .as_ref()
            .map(|files| files.iter().collect::<HashSet<_>>());
        for (path, k) in &known {
            // Reimports are additive. Dropping an entry from a manifest is not a file deletion.
            if selection
                .as_ref()
                .is_some_and(|files| !files.contains(path))
            {
                continue;
            }
            if !present.contains(path.as_str()) {
                if !k.missing {
                    removed.push(k.id);
                }
                if root.package_files.is_none() && k.active && !k.hash.is_empty() {
                    orphans
                        .entry(k.hash.clone())
                        .or_default()
                        .push((path.clone(), k.id));
                }
            }
        }
        drop(present);
        let complete = snapshot.errors.is_empty();
        let mut stats = Stats {
            errors: snapshot.errors,
            ..Default::default()
        };
        let projects = std::sync::Arc::new(snapshot.projects);
        let mut found_ids: HashMap<PathBuf, i64> = HashMap::new();
        let mut pbr: BTreeMap<(PathBuf, String), Vec<(i64, String, String)>> = BTreeMap::new();
        let mut entries = snapshot.entries.into_iter();
        loop {
            let block: Vec<_> = entries.by_ref().take(96).collect();
            if block.is_empty() {
                break;
            }
            if let Some(job) = job {
                let status: String = sqlx::query_scalar("SELECT status FROM scan_jobs WHERE id=?")
                    .bind(job)
                    .fetch_one(self.pool())
                    .await?;
                ensure!(status == "running", "Job cancelled");
            }
            let details: Vec<_> = block
                .into_iter()
                .map(|e| {
                    let k = known.remove(&e.relative);
                    (e, k)
                })
                .collect();
            let project_map = projects.clone();
            let (prepared, errors) = tokio::task::spawn_blocking(move || {
                let mut prepared = Vec::new();
                let mut errors = Vec::new();
                for (entry, previous) in details {
                    let owner = entry
                        .path
                        .parent()
                        .and_then(|p| p.ancestors().find_map(|p| project_map.get_key_value(p)));
                    let project = owner.map(|(_, f)| f.clone()).filter(|p| *p != entry.path);
                    let unchanged = previous.as_ref().is_some_and(|p| {
                        !p.missing
                            && p.parser_version == PARSER_VERSION
                            && p.size == entry.size
                            && p.modified == entry.modified
                            && p.path == local_path(&entry.path)
                            && p.project_file == project.as_ref().map(|v| local_path(v))
                    });
                    let old = previous.as_ref().map(|k| k.id);
                    if unchanged {
                        prepared.push(Prepared {
                            entry,
                            info: None,
                            hash: String::new(),
                            project,
                            old,
                            preview: false,
                        });
                        continue;
                    }
                    let info = extract::detect(&entry.path, owner.map(|(dir, _)| dir.as_path()));
                    let hash = if entry.directory {
                        String::new()
                    } else {
                        match extract::checksum(&entry.path) {
                            Ok(v) => v,
                            Err(error) => {
                                errors.push(format!("{}: {error}", entry.relative));
                                continue;
                            }
                        }
                    };
                    let preview = info.kind == "texture" && supported_image(&info.format)
                        || info.kind == "model" && sidecar(&entry.path).is_file();
                    prepared.push(Prepared {
                        entry,
                        info: Some(info),
                        hash,
                        old,
                        project,
                        preview,
                    });
                }
                (prepared, errors)
            })
            .await?;
            stats.errors.extend(errors);
            let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
            let mut thumbnails = Vec::new();
            for p in prepared {
                let asset = if let Some(mut info) = p.info {
                    let mut old = p.old;
                    if old.is_none() && !p.hash.is_empty() {
                        if let Some(candidates) = orphans.get_mut(&p.hash) {
                            if candidates.len() == 1 {
                                let (rel, id) = candidates.pop().unwrap();
                                sqlx::query("DELETE FROM asset_files WHERE root_id=? AND asset_id=? AND relative_path=? AND role='primary'")
                                    .bind(&root.id).bind(id).bind(rel).execute(&mut *tx).await?;
                                old = Some(id);
                                removed.retain(|i| *i != id);
                            }
                        }
                    }
                    let full = local_path(&p.entry.path);
                    if old.is_none() {
                        old = sqlx::query_scalar("SELECT id FROM assets WHERE path=?")
                            .bind(&full)
                            .fetch_optional(&mut *tx)
                            .await?;
                    }
                    if old.is_none() && !p.hash.is_empty() {
                        let candidates:Vec<(i64,String)>=sqlx::query_as("SELECT DISTINCT a.id,a.path FROM asset_files f JOIN assets a ON a.id=f.asset_id WHERE f.role='primary' AND f.checksum=? AND f.root_id<>? AND a.id IN (SELECT id FROM active_assets) LIMIT 2")
                            .bind(&p.hash).bind(&root.id).fetch_all(&mut *tx).await?;
                        if let [(moved, previous)] = candidates.as_slice() {
                            if std::fs::metadata(previous)
                                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                            {
                                sqlx::query(
                                    "DELETE FROM asset_files WHERE asset_id=? AND role='primary'",
                                )
                                .bind(moved)
                                .execute(&mut *tx)
                                .await?;
                                old = Some(*moved);
                            }
                        }
                    }
                    info.metadata["status"] = json!("available");
                    info.metadata["root_id"] = json!(root.id);
                    info.metadata["indexed_name"] = json!(&info.name);
                    info.metadata["indexed_kind"] = json!(&info.kind);
                    info.metadata["parser_version"] = json!(PARSER_VERSION);
                    info.metadata["modified"] = json!(p.entry.modified / 1_000_000_000);
                    info.metadata["project_file"] =
                        json!(p.project.as_ref().map(|p| local_path(p)));
                    if let Some(owner) = p.project.as_ref() {
                        info.metadata["engine"] = json!(if owner.is_dir() {
                            "unity"
                        } else if owner
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("uproject"))
                        {
                            "unreal"
                        } else {
                            "godot"
                        });
                    }
                    let aid = persist(&mut tx, &p.entry, &info, old).await?;
                    if p.preview && info.kind == "texture" {
                        thumbnails.push(aid);
                    }
                    if old.is_some() {
                        stats.updated += 1;
                    } else {
                        stats.added += 1;
                    }
                    let preview = p.preview.then(|| format!("/api/assets/{aid}/thumbnail"));
                    sqlx::query("UPDATE assets SET preview_url=? WHERE id=?")
                        .bind(preview)
                        .bind(aid)
                        .execute(&mut *tx)
                        .await?;
                    sqlx::query("INSERT INTO asset_files(asset_id,root_id,relative_path,role,size_bytes,modified_at,checksum) VALUES(?,?,?,'primary',?,?,?) ON CONFLICT(asset_id,root_id,relative_path,role) DO UPDATE SET size_bytes=excluded.size_bytes,modified_at=excluded.modified_at,checksum=excluded.checksum,missing=0")
                        .bind(aid).bind(&root.id).bind(&p.entry.relative).bind(p.entry.size).bind(p.entry.modified).bind(&p.hash).execute(&mut *tx).await?;
                    sqlx::query("DELETE FROM scan_refs WHERE source_id=?")
                        .bind(aid)
                        .execute(&mut *tx)
                        .await?;
                    for (dep, relation) in info.dependencies {
                        let path = extract::lexical_path(&dep);
                        sqlx::query(
                            "INSERT OR IGNORE INTO scan_refs(source_id,path,kind) VALUES(?,?,?)",
                        )
                        .bind(aid)
                        .bind(local_path(&path))
                        .bind(relation)
                        .execute(&mut *tx)
                        .await?;
                    }
                    if old.is_none() {
                        crate::model_glb::enqueue_new(&mut tx, aid).await?;
                    }
                    if info.format == "zip" || old.is_some() {
                        sqlx::query("DELETE FROM archive_members WHERE asset_id=?")
                            .bind(aid)
                            .execute(&mut *tx)
                            .await?;
                        for (block, entries) in info.entries.chunks(256).enumerate() {
                            let mut statement = sqlx::QueryBuilder::new(
                                "INSERT INTO archive_members(asset_id,ordinal,path,kind,size_bytes,compressed_bytes) ",
                            );
                            statement.push_values(
                                entries.iter().enumerate(),
                                |mut row, (i, entry)| {
                                    row.push_bind(aid)
                                        .push_bind((block * 256 + i) as i64)
                                        .push_bind(&entry.path)
                                        .push_bind(entry.kind)
                                        .push_bind(entry.size)
                                        .push_bind(entry.compressed);
                                },
                            );
                            statement.build().execute(&mut *tx).await?;
                        }
                    }
                    aid
                } else {
                    stats.skipped += 1;
                    p.old.unwrap()
                };
                if explicit_files {
                    crate::model_glb::enqueue_new(&mut tx, asset).await?;
                    let key = super::path_key(&local_path(&p.entry.path));
                    if exclusions.contains(&key) {
                        sqlx::query("DELETE FROM index_exclusions WHERE path=?")
                            .bind(key)
                            .execute(&mut *tx)
                            .await?;
                    }
                }
                if root.package_files.is_none()
                    && let Some((name, role)) = extract::pbr_role(&p.entry.path)
                {
                    let extension = p
                        .entry
                        .path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or_default()
                        .to_lowercase();
                    if supported_image(&extension)
                        || matches!(extension.as_str(), "dds" | "exr" | "ktx2" | "hdr")
                    {
                        pbr.entry((p.entry.path.parent().unwrap().to_owned(), name))
                            .or_default()
                            .push((asset, role.to_owned(), p.entry.relative.clone()));
                    }
                }
                found_ids.insert(p.entry.path, asset);
            }
            if let Some(job) = job {
                sqlx::query("UPDATE scan_jobs SET scanned=?,added=?,updated=?,skipped=?,errors=? WHERE id=?")
                    .bind(stats.added+stats.updated+stats.skipped).bind(stats.added).bind(stats.updated).bind(stats.skipped).bind(json!(stats.errors).to_string()).bind(job)
                    .execute(&mut *tx).await?;
            }
            tx.commit().await?;
            if let Some(queue) = self.thumbnail_queue.get() {
                for aid in thumbnails {
                    let _ = queue.send(aid);
                }
            }
        }
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        if let Some(job) = job {
            let state: String = sqlx::query_scalar("SELECT status FROM scan_jobs WHERE id=?")
                .bind(job)
                .fetch_one(&mut *tx)
                .await?;
            ensure!(state == "running", "Job cancelled");
        }
        if complete {
            for aid in removed {
                sqlx::query("UPDATE asset_files SET missing=1 WHERE root_id=? AND asset_id=? AND role='primary'").bind(id).bind(aid).execute(&mut *tx).await?;
                stats.missing+=sqlx::query("UPDATE assets SET metadata=json_set(metadata,'$.status','missing') WHERE id=? AND NOT EXISTS(SELECT 1 FROM asset_files WHERE asset_id=? AND role='primary' AND missing=0)")
                    .bind(aid).bind(aid).execute(&mut *tx).await?.rows_affected() as i64;
            }
        }
        if stats.added + stats.updated + stats.missing > 0
            || snapshot.signature != row.get::<String, _>("signature")
        {
            rebuild_relations(&mut tx, &root, &projects, &found_ids, pbr).await?;
            crate::model_glb::refresh_root(&mut tx, &root.id).await?;
        }
        let status = if snapshot.signature == "missing" {
            "missing"
        } else {
            "completed"
        };
        sqlx::query("UPDATE scan_roots SET last_scan=?,status=?,signature=? WHERE id=?")
            .bind(now())
            .bind(status)
            .bind(&snapshot.signature)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if let Some(job) = job {
            sqlx::query(
                "UPDATE scan_jobs SET status='completed',missing=?,finished=?,errors=? WHERE id=?",
            )
            .bind(stats.missing)
            .bind(now())
            .bind(json!(stats.errors).to_string())
            .bind(job)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(stats)
    }
}
pub(super) fn sidecar(path: &Path) -> PathBuf {
    path.parent()
        .unwrap_or(path)
        .join(".previews")
        .join(format!(
            "{}.png",
            path.file_stem().unwrap_or_default().to_string_lossy()
        ))
}
fn supported_image(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tga" | "gif")
}

async fn persist(
    db: &mut SqliteConnection,
    e: &Entry,
    info: &Detected,
    previous: Option<i64>,
) -> Result<i64> {
    let path = local_path(&e.path);
    let metadata = info.metadata.to_string();
    if let Some(id) = previous {
        sqlx::query("UPDATE assets SET name=CASE WHEN name=json_extract(metadata,'$.indexed_name') THEN ? ELSE name END,kind=CASE WHEN kind=json_extract(metadata,'$.indexed_kind') THEN ? ELSE kind END,path=?,format=?,size_bytes=?,metadata=json_patch(json_remove(metadata,'$.metadata_error','$.engine','$.engine_version','$.width','$.height','$.channels','$.unity_guid','$.unity_target','$.unity_references','$.archive_files','$.uncompressed_bytes'),?),updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?")
            .bind(&info.name).bind(&info.kind).bind(path).bind(&info.format).bind(e.size).bind(metadata).bind(id).execute(db).await?;
        Ok(id)
    } else {
        Ok(sqlx::query_scalar("INSERT INTO assets(name,kind,path,format,size_bytes,metadata) VALUES(?,?,?,?,?,?) RETURNING id")
            .bind(&info.name).bind(&info.kind).bind(path).bind(&info.format).bind(e.size).bind(metadata).fetch_one(db).await?)
    }
}

async fn rebuild_relations(
    db: &mut SqliteConnection,
    root: &Root,
    projects: &HashMap<PathBuf, PathBuf>,
    found: &HashMap<PathBuf, i64>,
    groups: BTreeMap<(PathBuf, String), Vec<(i64, String, String)>>,
) -> Result<()> {
    let id = &root.id;
    sqlx::query("DELETE FROM relations WHERE origin='parser' AND source_id IN (SELECT asset_id FROM asset_files WHERE root_id=? AND role='primary')")
        .bind(id).execute(&mut *db).await?;
    sqlx::query("INSERT OR IGNORE INTO relations SELECT s.source_id,a.id,s.kind,'parser' FROM scan_refs s JOIN assets a ON a.path=s.path JOIN assets src ON src.id=s.source_id WHERE a.id<>s.source_id AND json_extract(a.metadata,'$.status')='available' AND json_extract(src.metadata,'$.status')='available' AND (s.source_id IN (SELECT asset_id FROM asset_files WHERE root_id=? AND role='primary') OR a.id IN (SELECT asset_id FROM asset_files WHERE root_id=? AND role='primary'))")
        .bind(id).bind(id).execute(&mut *db).await?;
    sqlx::query("INSERT OR IGNORE INTO relations SELECT s.id,t.id,'depends_on','parser' FROM asset_files f
        JOIN assets s ON f.asset_id=s.id JOIN json_each(s.metadata,'$.unity_references') ref
        JOIN assets m ON m.format='meta' AND json_extract(m.metadata,'$.unity_guid')=ref.value AND json_extract(m.metadata,'$.project_file')=json_extract(s.metadata,'$.project_file')
        JOIN assets t ON t.path=json_extract(m.metadata,'$.unity_target') WHERE f.root_id=? AND f.role='primary' AND f.missing=0
        AND json_extract(m.metadata,'$.status')='available' AND json_extract(t.metadata,'$.status')='available' AND s.id<>t.id")
        .bind(id).execute(&mut *db).await?;
    for (path, aid) in found {
        if let Some(parent) = path
            .parent()
            .and_then(|d| d.ancestors().find_map(|dir| projects.get(dir)))
            .and_then(|p| found.get(p))
        {
            if parent != aid {
                sqlx::query("INSERT OR IGNORE INTO relations VALUES(?,?,'contains','parser')")
                    .bind(parent)
                    .bind(aid)
                    .execute(&mut *db)
                    .await?;
            }
        }
    }
    sqlx::query("DELETE FROM asset_files WHERE root_id=? AND role<>'primary'")
        .bind(id)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT OR IGNORE INTO asset_files SELECT r.source_id,f.root_id,f.relative_path,r.kind,f.size_bytes,f.modified_at,f.checksum,f.missing FROM relations r JOIN asset_files f ON f.asset_id=r.target_id AND f.role='primary' WHERE r.origin='parser' AND r.kind IN ('uses_texture','uses_material','depends_on') AND f.root_id=?")
        .bind(id).execute(&mut *db).await?;
    sqlx::query("UPDATE assets SET metadata=json_set(metadata,'$.status','missing') WHERE format='pbr' AND json_extract(metadata,'$.root_id')=?").bind(id).execute(&mut *db).await?;
    sqlx::query("DELETE FROM relations WHERE origin='pbr' AND source_id IN (SELECT id FROM assets WHERE format='pbr' AND json_extract(metadata,'$.root_id')=?)").bind(id).execute(&mut *db).await?;
    for ((dir, name), members) in groups {
        if members
            .iter()
            .map(|(_, role, _)| role)
            .collect::<HashSet<_>>()
            .len()
            < 2
        {
            continue;
        }
        let path = format!("pbr:{}", local_path(&dir.join(&name)));
        let excluded: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM index_exclusions WHERE path=?)")
                .bind(super::path_key(&path))
                .fetch_one(&mut *db)
                .await?;
        if excluded {
            continue;
        }
        let metadata = json!({"status":"available","root_id":id,"group":"pbr","texture_count":members.len(),"directory":local_path(&dir)});
        let group:i64=sqlx::query_scalar("INSERT INTO assets(name,kind,path,format,metadata) VALUES(?,'material',?,'pbr',?) ON CONFLICT(path) WHERE path<>'' DO UPDATE SET metadata=json_patch(assets.metadata,excluded.metadata) RETURNING id")
            .bind(&name).bind(&path).bind(metadata.to_string()).fetch_one(&mut *db).await?;
        let cover = members
            .iter()
            .find(|(_, r, _)| r == "albedo")
            .or(members.first())
            .unwrap()
            .0;
        sqlx::query(
            "UPDATE assets SET preview_url=(SELECT preview_url FROM assets WHERE id=?) WHERE id=?",
        )
        .bind(cover)
        .bind(group)
        .execute(&mut *db)
        .await?;
        for (member, role, _) in members {
            sqlx::query("INSERT OR IGNORE INTO asset_files SELECT ?,root_id,relative_path,?,size_bytes,modified_at,checksum,missing FROM asset_files WHERE asset_id=? AND role='primary' AND root_id=?")
                .bind(group).bind(role).bind(member).bind(id).execute(&mut *db).await?;
            sqlx::query("INSERT OR IGNORE INTO relations VALUES(?,?,'uses_texture','pbr')")
                .bind(group)
                .bind(member)
                .execute(&mut *db)
                .await?;
        }
        if let Some(project) = dir
            .ancestors()
            .find_map(|d| projects.get(d))
            .and_then(|p| found.get(p))
        {
            sqlx::query("INSERT OR IGNORE INTO relations VALUES(?,?,'contains','pbr')")
                .bind(project)
                .bind(group)
                .execute(&mut *db)
                .await?;
        }
    }
    sqlx::query("UPDATE assets SET metadata=json_set(metadata,'$.asset_count',(SELECT count(*) FROM project_members m WHERE m.project_id=assets.id)) WHERE kind='project' AND id IN (SELECT asset_id FROM asset_files WHERE root_id=? AND role='primary')")
        .bind(id).execute(db).await?;
    Ok(())
}
