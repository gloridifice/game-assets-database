use super::{
    Indexer, local_path, path_key,
    purge_file::{self, Identity, Probe},
};
use crate::store::{Error, TrashSelection};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Managed,
    Indexed,
    Protected,
    Missing,
}

#[derive(Serialize)]
struct FileEffect {
    path: String,
    action: Action,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    identity: Option<Identity>,
}

#[derive(Serialize)]
struct Plan {
    files: Vec<FileEffect>,
    cover_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_include_indexed_originals: Option<bool>,
    // These are bound into the token but not returned to the browser.
    generations: Vec<String>,
    exclusions: BTreeSet<String>,
}

#[derive(Serialize)]
pub(super) struct PurgePreview {
    token: String,
    files: Vec<PublicEffect>,
    cover_count: i64,
    retry_include_indexed_originals: Option<bool>,
}

#[derive(Serialize)]
struct PublicEffect {
    path: String,
    action: Action,
    reason: &'static str,
}

#[derive(Serialize, Deserialize)]
pub(super) struct PendingPurge {
    pub selection: TrashSelection,
    include_indexed_originals: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty", default)]
    approved: BTreeMap<String, Identity>,
}

impl Plan {
    fn token(&self, selection: &TrashSelection, key: &[u8; 32]) -> Result<String> {
        Ok(
            blake3::keyed_hash(key, &serde_json::to_vec(&(selection, self))?)
                .to_hex()
                .to_string(),
        )
    }
}

#[derive(Default)]
struct Candidate {
    path: String,
    checksums: BTreeSet<String>,
    primary: bool,
    derivative: bool,
    cache: bool,
    unsafe_registration: bool,
}

type Candidates = BTreeMap<String, Candidate>;

fn remember(candidates: &mut Candidates, path: String) -> &mut Candidate {
    candidates
        .entry(path_key(&path))
        .or_insert_with(|| Candidate {
            path,
            ..Default::default()
        })
}

fn registered(root: &str, relative: &str, single: bool) -> Option<String> {
    let (root, relative) = (Path::new(root), Path::new(relative));
    if !root.is_absolute()
        || root
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        || relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let path = if single {
        root.parent()?.join(relative)
    } else {
        root.join(relative)
    };
    if single && path_key(&local_path(&path)) != path_key(&local_path(root)) {
        return None;
    }
    Some(local_path(&path))
}

fn managed_upload(data: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(data.join("uploads")) else {
        return false;
    };
    let mut parts = relative.components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(a)), Some(Component::Normal(b))) if a == "packages" => {
            let digest = b.to_str().unwrap_or_default();
            digest.len() == 64
                && digest.bytes().all(|c| c.is_ascii_hexdigit())
                && parts.next().is_some()
        }
        (Some(Component::Normal(a)), Some(Component::Normal(id))) if a == "catalog-shares" => {
            id.to_str()
                .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok())
                && parts.next().is_some_and(|p| p.as_os_str() == "files")
                && parts.next().is_some()
        }
        (Some(Component::Normal(a)), Some(Component::Normal(_))) => {
            a.to_str().is_some_and(|s| uuid::Uuid::parse_str(s).is_ok()) && parts.next().is_none()
        }
        _ => false,
    }
}

fn protected_catalog_path(data: &Path, path: &Path, managed: bool) -> bool {
    let key = path_key(&local_path(path));
    let base = path_key(&local_path(data));
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    (!managed && (key == base || key.starts_with(&format!("{base}/"))))
        || [
            ".db", ".sqlite", ".sqlite3", "-journal", "-wal", "-shm", ".partial",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

fn cache_owner(name: &str) -> Option<i64> {
    if let Some((id, revision)) = name
        .strip_prefix("model-")?
        .strip_suffix(".webp")
        .and_then(|n| n.split_once('-'))
    {
        if revision.len() == 64 && revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return id.parse().ok();
        }
    }
    None
}

fn texture_cache_owner(name: &str) -> Option<i64> {
    let (id, revision) = name
        .strip_prefix("v2-")?
        .strip_suffix(".png")?
        .split_once('-')?;
    revision.parse::<u64>().ok()?;
    id.parse().ok()
}

fn effects(
    data: &Path,
    selected: &[i64],
    mut candidates: Candidates,
    references: BTreeMap<String, String>,
    preview_refs: BTreeSet<i64>,
    retry: Option<PendingPurge>,
) -> Result<Vec<FileEffect>> {
    let cache = data.join("thumbnails");
    match purge_file::pin_directory(&cache) {
        Ok(_pins) => {
            for entry in fs::read_dir(&cache)? {
                let entry = entry?;
                let name = entry.file_name();
                if let Some(owner) = name
                    .to_str()
                    .and_then(|n| cache_owner(n).or_else(|| texture_cache_owner(n)))
                    && selected.binary_search(&owner).is_ok()
                {
                    let c = remember(&mut candidates, local_path(&entry.path()));
                    c.cache = !preview_refs.contains(&owner);
                    c.unsafe_registration |= preview_refs.contains(&owner);
                }
            }
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
            ) =>
        {
            ()
        }
        Err(e) => {
            return Err(e)
                .with_context(|| format!("Inspect thumbnail storage {}", cache.display()));
        }
    }
    let mut files = candidates
        .into_iter()
        .map(|(key, c)| {
            let path = PathBuf::from(&c.path);
            let managed = c.cache || c.derivative || managed_upload(data, &path);
            let (action, reason, identity) = if references.contains_key(&key) {
                (
                    Action::Protected,
                    "Referenced by another catalog record",
                    None,
                )
            } else if c.unsafe_registration || (!c.primary && !c.cache && !c.derivative) {
                (
                    Action::Protected,
                    "Not an owned primary file or exclusive generated artifact",
                    None,
                )
            } else if protected_catalog_path(data, &path, managed) {
                (Action::Protected, "Catalog or backup location", None)
            } else {
                match purge_file::probe(&path).with_context(|| format!("Inspect {}", c.path))? {
                    Probe::Missing => (Action::Missing, "Already absent", None),
                    Probe::Protected(reason) => (Action::Protected, reason, None),
                    Probe::File(identity)
                        if !c.cache
                            && (c.checksums.len() != 1
                                || !purge_file::verified_digest(
                                    &identity,
                                    c.checksums.first().unwrap(),
                                )) =>
                    {
                        (
                            Action::Protected,
                            "Contents do not match the indexed file",
                            None,
                        )
                    }
                    Probe::File(identity)
                        if retry
                            .as_ref()
                            .is_some_and(|r| r.approved.get(&c.path) != Some(&identity)) =>
                    {
                        (
                            Action::Protected,
                            "Not approved by the pending operation or file has changed",
                            None,
                        )
                    }
                    Probe::File(identity) if managed => {
                        (Action::Managed, "Managed by Asset Atlas", Some(identity))
                    }
                    Probe::File(identity) => (
                        Action::Indexed,
                        "Indexed original (optional)",
                        Some(identity),
                    ),
                }
            };
            Ok(FileEffect {
                path: c.path,
                action,
                reason,
                identity,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    // Alternate names (including Linux bind mounts) can share an identity without
    // increasing the link count. Match surviving references by identity as well.
    let has_targets = files.iter().any(|f| f.identity.is_some());
    #[cfg(windows)]
    let target_drives: BTreeSet<_> = files
        .iter()
        .filter(|f| f.identity.is_some())
        .filter_map(|f| drive(&f.path))
        .collect();
    let mut used_ids = BTreeSet::new();
    for path in references.values().filter(|_| has_targets) {
        #[cfg(windows)]
        if !drive(path).is_some_and(|d| target_drives.contains(&d)) {
            continue;
        }
        if let Some(key) = purge_file::reference_id(Path::new(path))
            .with_context(|| format!("Cannot verify a surviving reference: {path}"))?
        {
            used_ids.insert(key);
        }
    }
    for file in &mut files {
        if file
            .identity
            .as_ref()
            .is_some_and(|id| used_ids.contains(&id.file_key()))
        {
            file.identity = None;
            file.action = Action::Protected;
            file.reason = "Referenced by another catalog record (same file identity)";
        }
    }
    Ok(files)
}

#[cfg(windows)]
fn drive(path: &str) -> Option<u8> {
    let bytes = path.as_bytes();
    (bytes.get(1) == Some(&b':') && bytes.first().is_some_and(u8::is_ascii_alphabetic))
        .then(|| bytes[0].to_ascii_lowercase())
}

impl Indexer {
    async fn pending_purge_in(db: &mut SqliteConnection) -> Result<Option<PendingPurge>> {
        let raw: Option<String> = sqlx::query_scalar("SELECT plan FROM purge_journal WHERE id=1")
            .fetch_optional(db)
            .await?;
        Ok(raw.as_deref().map(serde_json::from_str).transpose()?)
    }

    pub async fn pending_purge(&self) -> Result<Option<serde_json::Value>> {
        let mut db = self.pool().acquire().await?;
        Ok(Self::pending_purge_in(&mut db)
            .await?
            .map(|p| serde_json::json!({"selection":p.selection})))
    }

    async fn purge_plan(
        &self,
        db: &mut SqliteConnection,
        selection: &TrashSelection,
    ) -> Result<Plan> {
        selection.require_trashed(db).await?;
        let retry = Self::pending_purge_in(db).await?;
        if retry.as_ref().is_some_and(|p| &p.selection != selection) {
            return Err(
                Error::Conflict("Finish the pending permanent deletion first".into()).into(),
            );
        }
        let generations = sqlx::query_scalar("SELECT generation FROM asset_trash WHERE asset_id IN (SELECT value FROM json_each(?))
            UNION ALL SELECT generation FROM collection_trash WHERE collection_id IN (SELECT value FROM json_each(?)) ORDER BY generation")
            .bind(selection.asset_ids()).bind(selection.collection_ids()).fetch_all(&mut *db).await?;
        let cover_count = sqlx::query_scalar("SELECT count(*) FROM collection_covers WHERE collection_id IN (SELECT value FROM json_each(?))")
            .bind(selection.collection_ids()).fetch_one(&mut *db).await?;
        let mut candidates = Candidates::new();
        let mut exclusions = BTreeSet::new();
        let mut references = BTreeMap::new();
        let mut primary_paths = BTreeMap::new();
        let data = PathBuf::from(local_path(&self.data_dir));
        let mut preview_refs = BTreeSet::new();
        if !selection.assets.is_empty() {
            let rows = sqlx::query(
                "SELECT id,path,preview_url FROM assets WHERE path<>'' OR preview_url IS NOT NULL",
            )
            .fetch_all(&mut *db)
            .await?;
            for row in rows {
                let id: i64 = row.get("id");
                let path: String = row.get("path");
                if selection.assets.binary_search(&id).is_ok() {
                    if Path::new(&path).is_absolute() || path.starts_with("pbr:") {
                        exclusions.insert(path_key(&path));
                    }
                    if Path::new(&path).is_absolute() {
                        primary_paths.insert(id, path_key(&path));
                        remember(&mut candidates, path);
                    }
                } else {
                    if Path::new(&path).is_absolute() {
                        references.insert(path_key(&path), path);
                    }
                    if let Some(owner) = row
                        .get::<Option<&str>, _>("preview_url")
                        .and_then(|u| u.strip_prefix("/api/assets/"))
                        .and_then(|u| u.split('/').next())
                        .and_then(|u| u.parse().ok())
                    {
                        preview_refs.insert(owner);
                    }
                }
            }
            let rows = sqlx::query("SELECT f.asset_id,f.relative_path,f.role,f.checksum,r.path,r.single_file FROM asset_files f JOIN index_sources r ON r.id=f.root_id").fetch_all(&mut *db).await?;
            for row in rows {
                let id = row.get::<i64, _>("asset_id");
                let Some(path) = registered(
                    row.get("path"),
                    row.get("relative_path"),
                    row.get("single_file"),
                ) else {
                    continue;
                };
                let key = path_key(&path);
                if selection.assets.binary_search(&id).is_err() {
                    references.insert(key, path);
                    continue;
                }
                // A root edited since its last scan can point at an unrelated same-named copy.
                let primary =
                    row.get::<&str, _>("role") == "primary" && primary_paths.get(&id) == Some(&key);
                let c = remember(&mut candidates, path);
                if primary {
                    c.primary = true;
                    c.checksums.insert(row.get("checksum"));
                }
            }
            // Managed GLB files have an explicit registry. Do not infer ownership of
            // unregistered bytes merely from an asset-ID-shaped filename.
            let derivatives: Vec<(i64,String,Option<String>)> = sqlx::query_as("SELECT asset_id,file_key,checksum FROM model_glb_derivatives WHERE file_key IS NOT NULL")
                .fetch_all(&mut *db).await?;
            for (id, name, checksum) in derivatives {
                if Path::new(&name).file_name().and_then(|s| s.to_str()) != Some(name.as_str()) {
                    continue;
                }
                let path = local_path(&data.join(crate::model_glb::DIR).join(&name));
                if selection.assets.binary_search(&id).is_err() {
                    references.insert(path_key(&path), path);
                } else if crate::model_glb::owns_key(id, &name) {
                    let candidate = remember(&mut candidates, path);
                    candidate.derivative = true;
                    candidate.checksums.insert(checksum.unwrap_or_default());
                }
            }
            let refs: Vec<String> = sqlx::query_scalar("SELECT path FROM scan_refs WHERE source_id NOT IN (SELECT value FROM json_each(?))")
                .bind(selection.asset_ids()).fetch_all(&mut *db).await?;
            references.extend(
                refs.into_iter()
                    .filter(|p| Path::new(p).is_absolute())
                    .map(|p| (path_key(&p), p)),
            );
        }
        let retry_include_indexed_originals = retry.as_ref().map(|p| p.include_indexed_originals);
        let selected = selection.assets.clone();
        let files = if selected.is_empty() {
            vec![]
        } else {
            tokio::task::spawn_blocking(move || {
                effects(
                    &data,
                    &selected,
                    candidates,
                    references,
                    preview_refs,
                    retry,
                )
            })
            .await??
        };
        Ok(Plan {
            files,
            cover_count,
            retry_include_indexed_originals,
            generations,
            exclusions,
        })
    }

    pub async fn preview_purge(&self, selection: TrashSelection) -> Result<impl Serialize> {
        let selection = selection.normalized()?;
        let _guard = self.pause_scanning().await?;
        let mut tx = self.pool().begin().await?;
        let plan = self.purge_plan(&mut tx, &selection).await?;
        tx.commit().await?;
        Ok(PurgePreview {
            token: plan.token(&selection, &self.purge_key)?,
            cover_count: plan.cover_count,
            retry_include_indexed_originals: plan.retry_include_indexed_originals,
            files: plan
                .files
                .into_iter()
                .map(|f| PublicEffect {
                    path: f.path,
                    action: f.action,
                    reason: f.reason,
                })
                .collect(),
        })
    }

    pub async fn confirm_purge(
        &self,
        selection: TrashSelection,
        token: String,
        include_indexed_originals: bool,
    ) -> Result<()> {
        // A dropped request must not release the indexing lock during filesystem execution.
        let this = self.clone();
        tokio::spawn(async move {
            this.execute_purge(selection, token, include_indexed_originals)
                .await
        })
        .await?
    }

    async fn execute_purge(
        &self,
        selection: TrashSelection,
        token: String,
        include_indexed_originals: bool,
    ) -> Result<()> {
        let selection = selection.normalized()?;
        let _guard = self.pause_scanning().await?;
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let plan = self.purge_plan(&mut tx, &selection).await?;
        if token != plan.token(&selection, &self.purge_key)? {
            return Err(Error::Conflict(
                "Purge preview is stale. Review a new preview before retrying.".into(),
            )
            .into());
        }
        if plan
            .retry_include_indexed_originals
            .is_some_and(|choice| choice != include_indexed_originals)
        {
            return Err(
                Error::Conflict("Retry using the original indexed-file choice".into()).into(),
            );
        }
        let approved: BTreeMap<_, _> = plan
            .files
            .into_iter()
            .filter(|f| {
                f.action == Action::Managed
                    || (include_indexed_originals && f.action == Action::Indexed)
            })
            .filter_map(|f| f.identity.map(|identity| (f.path, identity)))
            .collect();
        // Acquire every destructive handle before any journal or catalog write. A
        // stale identity or sharing violation cannot leave a half-executed batch.
        let (approved, pinned) = tokio::task::spawn_blocking(move || -> Result<_> {
            let pinned = approved.iter().map(|(path,id)| {
                let file = purge_file::pin_for_delete(Path::new(path),id).map_err(|error| {
                    if error.kind() == io::ErrorKind::InvalidData {
                        anyhow::Error::from(Error::Conflict(format!("{path} changed; review a new purge preview")))
                    } else {
                        anyhow::Error::new(error).context(format!("Cannot prepare deletion of {path}; close programs using the file and preview again"))
                    }
                })?;
                Ok((path.clone(),file))
            }).collect::<Result<Vec<_>>>()?;
            Ok((approved,pinned))
        }).await??;
        if !approved.is_empty() && plan.retry_include_indexed_originals.is_none() {
            let entry = PendingPurge {
                selection: selection.clone(),
                include_indexed_originals,
                approved,
            };
            sqlx::query("INSERT INTO purge_journal VALUES(1,?,?)")
                .bind(serde_json::to_string(&selection)?)
                .bind(serde_json::to_string(&entry)?)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        }
        selection.require_trashed(&mut tx).await?;
        if !pinned.is_empty() {
            tokio::task::spawn_blocking(move || -> Result<()> {
                for (path, file) in pinned {
                    file.unlink(Path::new(&path)).with_context(|| {
                        format!("Cannot delete {path}; resolve the file error and retry from Trash")
                    })?;
                }
                Ok(())
            })
            .await??;
        }
        for path in plan.exclusions {
            sqlx::query("INSERT OR IGNORE INTO index_exclusions VALUES(?)")
                .bind(path)
                .execute(&mut *tx)
                .await?;
        }
        // Preserve the effective license before cascading the source membership; existing overrides win.
        sqlx::query("INSERT OR IGNORE INTO asset_licenses(asset_id,license) SELECT s.asset_id,l.license
            FROM license_sources s JOIN collection_licenses l ON l.collection_id=s.collection_id
            WHERE s.collection_id IN (SELECT value FROM json_each(?)) AND s.asset_id NOT IN (SELECT value FROM json_each(?))")
            .bind(selection.collection_ids()).bind(selection.asset_ids()).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM assets WHERE id IN (SELECT value FROM json_each(?))")
            .bind(selection.asset_ids())
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM collections WHERE id IN (SELECT value FROM json_each(?))")
            .bind(selection.collection_ids())
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM purge_journal WHERE id=1")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}
