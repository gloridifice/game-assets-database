//! Catalog-owned model GLBs. Original bytes and file registrations are never rewritten.
mod converter;
mod glb;
mod history;

use crate::indexer::local_path;
use anyhow::{Context, Result, ensure};
pub(crate) use history::backfill;
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

pub(crate) const SCHEMA: &str = include_str!("model_glb/schema.sql");
pub(crate) const DIR: &str = "model-glb";
const FORMATS: &str = "('fbx','obj','gltf','blend','glb')";

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ModelFormat {
    #[default]
    Original,
    Glb,
}

#[derive(Clone, Copy)]
struct Catalog {
    active: &'static str,
}
impl Catalog {
    async fn detect(db: &SqlitePool) -> Result<Self> {
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='active_assets' AND type='view')",
        )
        .fetch_one(db)
        .await?;
        let trash: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='asset_trash' AND type='table')",
        )
        .fetch_one(db)
        .await?;
        ensure!(active || !trash, "Catalog trash schema is incomplete");
        Ok(Self {
            active: if active { "active_assets" } else { "assets" },
        })
    }
    const CURRENT: Self = Self {
        active: "active_assets",
    };
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp(String, u64, i64);
impl Stamp {
    fn current(path: &Path) -> Result<Self> {
        let actual = path.canonicalize()?;
        ensure!(
            same_path(Path::new(&local_path(&actual)), path),
            "Input no longer resolves to its registered location"
        );
        let meta = fs::metadata(actual)?;
        ensure!(meta.is_file(), "Model input is not a regular file");
        let modified = meta
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
            .try_into()?;
        Ok(Self(local_path(path), meta.len(), modified))
    }
    fn matches(&self) -> bool {
        Self::current(Path::new(&self.0)).is_ok_and(|s| s == *self)
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        local_path(a)
            .replace('/', "\\")
            .eq_ignore_ascii_case(&local_path(b).replace('/', "\\"))
    } else {
        a == b
    }
}

#[derive(Serialize)]
struct Registered {
    relative_path: String,
    root: String,
    single_file: bool,
    role: String,
    size_bytes: i64,
    modified_at: i64,
    checksum: String,
    missing: bool,
}
struct Source {
    path: PathBuf,
    root: PathBuf,
    format: String,
    checksum: String,
    size: i64,
    revision: String,
}

async fn source(db: &mut SqliteConnection, catalog: Catalog, id: i64) -> Result<Option<Source>> {
    let Some((path, format, available)) = sqlx::query_as::<_, (String, String, bool)>(sqlx::AssertSqlSafe(format!(
        "SELECT path,format,coalesce(json_extract(metadata,'$.status'),'')<>'missing' FROM {} WHERE id=? AND kind='model' AND format IN {FORMATS}", catalog.active)))
        .bind(id).fetch_optional(&mut *db).await? else { return Ok(None) };
    if !available {
        return Ok(None);
    }
    let files: Vec<Registered> = sqlx::query_as::<_, (String,String,bool,String,i64,i64,String,bool)>("SELECT f.relative_path,r.path,r.single_file,f.role,f.size_bytes,f.modified_at,f.checksum,f.missing FROM asset_files f JOIN index_sources r ON r.id=f.root_id WHERE f.asset_id=? ORDER BY f.role,r.path,f.relative_path,f.checksum")
        .bind(id).fetch_all(&mut *db).await?.into_iter().map(|(relative_path,root,single_file,role,size_bytes,modified_at,checksum,missing)| Registered { relative_path,root,single_file,role,size_bytes,modified_at,checksum,missing }).collect();
    let refs: Vec<(String, String)> =
        sqlx::query_as("SELECT path,kind FROM scan_refs WHERE source_id=? ORDER BY path,kind")
            .bind(id)
            .fetch_all(&mut *db)
            .await?;
    let full = PathBuf::from(&path);
    for file in &files {
        let base = Path::new(&file.root);
        let rel = Path::new(&file.relative_path);
        if file.role != "primary"
            || file.missing
            || !base.is_absolute()
            || base
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
            || !rel.components().all(|c| matches!(c, Component::Normal(_)))
        {
            continue;
        }
        let root = if file.single_file {
            base.parent().context("Invalid model scan root")?
        } else {
            base
        };
        let candidate = root.join(rel);
        if full
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(&format))
            && same_path(&candidate, &full)
            && (!file.single_file || same_path(&candidate, base))
        {
            let revision = blake3::hash(&serde_json::to_vec(&(&path, &format, &files, &refs))?)
                .to_hex()
                .to_string();
            return Ok(Some(Source {
                path: full,
                root: root.to_owned(),
                format,
                checksum: file.checksum.clone(),
                size: file.size_bytes,
                revision,
            }));
        }
    }
    Ok(None)
}

pub(crate) async fn enqueue_new(db: &mut SqliteConnection, id: i64) -> Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!("INSERT OR IGNORE INTO model_glb_derivatives(asset_id) SELECT id FROM active_assets WHERE id=? AND kind='model' AND format IN {FORMATS}")))
        .bind(id).execute(db).await?;
    Ok(())
}

pub(crate) async fn refresh_root(db: &mut SqliteConnection, root: &str) -> Result<()> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as("SELECT d.asset_id,d.revision,d.inputs FROM model_glb_derivatives d JOIN active_assets a ON a.id=d.asset_id WHERE d.state='ready' AND EXISTS(SELECT 1 FROM asset_files f WHERE f.asset_id=d.asset_id AND f.root_id=? AND f.role='primary')")
        .bind(root).fetch_all(&mut *db).await?;
    for (id, revision, inputs) in rows {
        let input: Vec<Stamp> = serde_json::from_str(&inputs)?;
        if let Some(s) = source(db, Catalog::CURRENT, id).await?
            && (s.revision != revision || !input.iter().all(Stamp::matches))
        {
            sqlx::query("UPDATE model_glb_derivatives SET state='pending' WHERE asset_id=? AND state='ready'")
                .bind(id).execute(&mut *db).await?;
        }
    }
    Ok(())
}

struct Record {
    state: String,
    revision: Option<String>,
    inputs: String,
    file_key: Option<String>,
    checksum: Option<String>,
    size_bytes: Option<i64>,
    error: Option<String>,
}

pub(crate) struct Artifact {
    pub path: PathBuf,
    pub checksum: String,
    pub size: u64,
}

pub(crate) fn owns_key(id: i64, name: &str) -> bool {
    name.strip_prefix(&format!("{id}-"))
        .and_then(|s| s.strip_suffix(".glb"))
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn managed_directory(data: &Path) -> Result<PathBuf> {
    let path = PathBuf::from(local_path(data)).join(DIR);
    ensure!(
        same_path(&PathBuf::from(local_path(&path.canonicalize()?)), &path),
        "GLB storage path was redirected"
    );
    Ok(path)
}

#[derive(Serialize)]
pub(crate) struct Status {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

pub(crate) async fn status(
    db: &mut SqliteConnection,
    data: &Path,
    id: i64,
) -> Result<(Status, Option<Artifact>)> {
    let s = source(db, Catalog::CURRENT, id).await?;
    let row = sqlx::query_as::<_, (String,Option<String>,String,Option<String>,Option<String>,Option<i64>,Option<String>)>("SELECT state,revision,inputs,file_key,checksum,size_bytes,error FROM model_glb_derivatives WHERE asset_id=?")
        .bind(id).fetch_optional(&mut *db).await?.map(|(state,revision,inputs,file_key,checksum,size_bytes,error)| Record { state,revision,inputs,file_key,checksum,size_bytes,error });
    let mut result = Status {
        state: "unavailable",
        error: None,
        revision: None,
    };
    let Some(s) = s else {
        return Ok((result, None));
    };
    if let Some(r) = row {
        result.state = match r.state.as_str() {
            "failed" => {
                result.error = r.error;
                "failed"
            }
            "pending" => "pending",
            "running" => "running",
            "ready" => "unavailable",
            _ => unreachable!(),
        };
        if r.state == "failed" || (r.state != "ready" && s.format != "glb") {
            return Ok((result, None));
        }
        if let Some(key) = r.file_key.filter(|key| owns_key(id, key)) {
            let inputs: Vec<Stamp> = serde_json::from_str(&r.inputs)?;
            if r.revision.as_deref() == Some(&s.revision)
                && !inputs.is_empty()
                && inputs.iter().all(Stamp::matches)
                && let (Some(checksum), Some(size)) = (r.checksum, r.size_bytes)
                && let Ok(dir) = managed_directory(data)
                && let Ok(stamp) = Stamp::current(&dir.join(&key))
                && stamp.1 == size as u64
            {
                result.state = "ready";
                result.revision = Some(checksum.clone());
                return Ok((
                    result,
                    Some(Artifact {
                        path: dir.join(key),
                        checksum,
                        size: size as u64,
                    }),
                ));
            }
        }
    }
    if s.format == "glb" {
        let value = tokio::task::spawn_blocking(move || -> Result<Artifact> {
            let stamp = verify_source(&s)?;
            glb::validate(&s.path)?;
            ensure!(stamp.matches(), "Model source changed while validating GLB");
            Ok(Artifact {
                path: s.path,
                checksum: s.checksum,
                size: stamp.1,
            })
        })
        .await?;
        match value {
            Ok(file) => {
                result.state = "ready";
                result.revision = Some(file.checksum.clone());
                return Ok((result, Some(file)));
            }
            Err(e) if result.state == "unavailable" => {
                result.state = "failed";
                result.error = Some(format!("{e:#}"));
            }
            Err(_) => (),
        }
    }
    Ok((result, None))
}

fn verify_source(s: &Source) -> Result<Stamp> {
    let stamp = Stamp::current(&s.path)?;
    ensure!(
        stamp.1 <= glb::MAX_BYTES && stamp.1 == s.size as u64,
        "Original file size changed; rescan the source"
    );
    ensure!(
        digest(&s.path)? == s.checksum,
        "Original file contents changed; rescan the source"
    );
    Ok(stamp)
}

fn digest(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut digest = blake3::Hasher::new();
    digest.update_reader(&mut file)?;
    Ok(digest.finalize().to_hex().to_string())
}

pub(crate) async fn retry(db: &SqlitePool, data: &Path, id: i64) -> Result<()> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    ensure!(
        source(&mut tx, Catalog::CURRENT, id).await?.is_some(),
        crate::store::Error::NotFound
    );
    if status(&mut tx, data, id).await?.0.state == "ready" {
        return Ok(());
    }
    sqlx::query("INSERT INTO model_glb_derivatives(asset_id) VALUES(?) ON CONFLICT(asset_id) DO UPDATE SET state='pending',error=NULL WHERE state IN ('ready','failed')")
        .bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) fn spawn(db: SqlitePool, data: PathBuf) {
    tokio::spawn(async move {
        if let Err(e) = converter::serve(&db, &data).await {
            eprintln!("GLB worker paused: {e:#}");
        }
    });
}
