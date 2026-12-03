mod extract;
mod model_thumbs;
mod package;
mod purge;
mod purge_file;
mod scan;
#[cfg(test)]
mod tests;
mod view;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::store::Store;
pub(crate) use extract::{local_path, modified as file_modified};
pub use view::{asset_files, asset_relations, project_assets};

pub(crate) const DEFAULT_MANIFEST: &str = "meta.import.json";

fn path_key(path: &str) -> String {
    if cfg!(windows) {
        path.replace('\\', "/").to_lowercase()
    } else {
        path.to_owned()
    }
}

/// Do not mistake a curated package for a recursive directory import.
pub(crate) fn ordinary_source(path: &Path) -> Result<()> {
    ensure!(
        !path.is_dir() || !path.join(DEFAULT_MANIFEST).try_exists()?,
        "此目录含有 meta.import.json。请使用「导入资产 → 合集包」或 import_collection_package，仅导入清单成员"
    );
    Ok(())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Clone)]
pub struct Indexer {
    store: Store,
    data_dir: PathBuf,
    scan_lock: Arc<Mutex<()>>,
    purge_key: [u8; 32],
    thumbnail_queue: Arc<std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<i64>>>,
    cache_bytes: Arc<std::sync::Mutex<Option<u64>>>,
}

pub struct IndexedPath {
    pub root_id: String,
    pub ids: Vec<i64>,
    pub imported: i64,
    pub updated: i64,
    pub skipped: i64,
    pub errors: Vec<String>,
}

#[derive(Clone)]
struct Root {
    id: String,
    path: PathBuf,
    recursive: bool,
    ignores: Vec<String>,
    single: bool,
    package_files: Option<Vec<String>>,
}

impl Root {
    fn from_row(row: &SqliteRow) -> Self {
        Self {
            id: row.get("id"),
            path: PathBuf::from(row.get::<String, _>("path")),
            recursive: row.get("recursive"),
            single: row.get("single_file"),
            package_files: row
                .get::<Option<String>, _>("package_files")
                .map(|s| serde_json::from_str(&s).unwrap_or_default()),
            ignores: serde_json::from_str(&row.get::<String, _>("ignores")).unwrap_or_default(),
        }
    }
    fn base(&self) -> &Path {
        if self.single {
            self.path.parent().unwrap_or(&self.path)
        } else {
            &self.path
        }
    }
}

const ROOTS: &str = "SELECT r.*, (SELECT count(*) FROM asset_files f WHERE f.root_id=r.id AND f.role='primary' AND f.missing=0 AND f.asset_id IN (SELECT id FROM active_assets)) AS count FROM index_sources r";
const JOBS: &str =
    "SELECT j.*,r.name AS root_name FROM scan_jobs j JOIN scan_roots r ON j.root_id=r.id";

fn root_value(row: &SqliteRow) -> Value {
    let root = Root::from_row(row);
    json!({"id":root.id,"path":root.path,"name":row.get::<String,_>("name"),"enabled":row.get::<bool,_>("enabled"),
        "package":root.package_files.is_some(),"recursive":root.recursive,"ignores":root.ignores,"status":row.get::<String,_>("status"),
        "lastScanAt":row.get::<Option<i64>,_>("last_scan"),"lastJobId":row.get::<Option<String>,_>("last_job"),"assetCount":row.get::<i64,_>("count")})
}

fn job_value(row: &SqliteRow) -> Value {
    let errors: Vec<String> =
        serde_json::from_str(&row.get::<String, _>("errors")).unwrap_or_default();
    json!({"id":row.get::<String,_>("id"),"rootId":row.get::<String,_>("root_id"),"rootName":row.get::<String,_>("root_name"),
        "status":row.get::<String,_>("status"),"startedAt":row.get::<i64,_>("started"),"finishedAt":row.get::<Option<i64>,_>("finished"),
        "scanned":row.get::<i64,_>("scanned"),"added":row.get::<i64,_>("added"),"updated":row.get::<i64,_>("updated"),
        "skipped":row.get::<i64,_>("skipped"),"missing":row.get::<i64,_>("missing"),"errors":errors})
}

impl Indexer {
    pub fn open(store: Store, data_dir: PathBuf) -> Result<Self> {
        Ok(Self {
            store,
            data_dir: data_dir.canonicalize()?,
            scan_lock: Arc::new(Mutex::new(())),
            purge_key: *blake3::hash(Uuid::new_v4().as_bytes()).as_bytes(),
            thumbnail_queue: Default::default(),
            cache_bytes: Default::default(),
        })
    }
    fn pool(&self) -> &SqlitePool {
        &self.store.pool
    }
    pub async fn pause_scanning(&self) -> Result<(tokio::sync::MutexGuard<'_, ()>, std::fs::File)> {
        let local = self.scan_lock.lock().await;
        let directory = self.data_dir.join("locks");
        let shared = tokio::task::spawn_blocking(move || -> Result<_> {
            std::fs::create_dir_all(&directory)?;
            let file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(directory.join("catalog-files.lock"))?;
            file.lock()?;
            Ok(file)
        })
        .await??;
        Ok((local, shared))
    }

    pub(crate) async fn require_no_pending_purge(&self) -> Result<()> {
        let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM purge_journal)")
            .fetch_one(self.pool())
            .await?;
        if pending {
            return Err(crate::store::Error::Conflict(
                "Finish the pending permanent deletion before changing indexed files".into(),
            )
            .into());
        }
        Ok(())
    }

    pub fn start_watcher(&self) {
        let (sender, mut requests) = tokio::sync::mpsc::unbounded_channel::<i64>();
        if self.thumbnail_queue.set(sender).is_err() {
            return;
        }
        let thumbnails = self.clone();
        tokio::spawn(async move {
            while let Some(asset) = requests.recv().await {
                let _ = thumbnails.thumbnail(&asset.to_string()).await;
            }
        });
        let this = self.clone();
        tokio::spawn(async move {
            // Pending jobs from a stopped server can be safely resumed.
            let previous: Vec<(String, String)> = sqlx::query_as(
                "SELECT id,root_id FROM scan_jobs WHERE status IN ('queued','running')",
            )
            .fetch_all(this.pool())
            .await
            .unwrap_or_default();
            for (job, root) in previous {
                this.launch(root, job);
            }
            loop {
                tokio::time::sleep(Duration::from_secs(12)).await;
                let enabled: Option<String> =
                    sqlx::query_scalar("SELECT 'false' WHERE EXISTS(SELECT 1 FROM purge_journal) UNION ALL
                            SELECT value FROM app_settings WHERE key='watchEnabled' AND NOT EXISTS(SELECT 1 FROM purge_journal)")
                        .fetch_optional(this.pool())
                        .await
                        .unwrap_or_default();
                if enabled.as_deref() == Some("false") {
                    continue;
                }
                let Ok(rows) = sqlx::query("SELECT * FROM index_sources WHERE enabled=1 AND status NOT IN ('queued','running')")
                    .fetch_all(this.pool()).await else { continue };
                for row in rows {
                    let root = Root::from_row(&row);
                    let id = root.id.clone();
                    let old: String = row.get("signature");
                    let data = this.data_dir.clone();
                    let snapshot =
                        tokio::task::spawn_blocking(move || scan::inventory(&root, &data)).await;
                    if let Ok(Ok(snapshot)) = snapshot {
                        if snapshot.signature != old {
                            let _ = this.rescan(&id).await;
                        }
                    }
                }
            }
        });
    }
    pub async fn roots(&self) -> Result<Value> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{ROOTS} ORDER BY name COLLATE NOCASE"
        )))
        .fetch_all(self.pool())
        .await?;
        Ok(Value::Array(rows.iter().map(root_value).collect()))
    }
    pub async fn root(&self, id: &str) -> Result<Value> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!("{ROOTS} WHERE r.id=?")))
            .bind(id)
            .fetch_one(self.pool())
            .await?;
        Ok(root_value(&row))
    }
    pub async fn jobs(&self) -> Result<Value> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{JOBS} ORDER BY j.started DESC,j.rowid DESC LIMIT 200"
        )))
        .fetch_all(self.pool())
        .await?;
        Ok(Value::Array(rows.iter().map(job_value).collect()))
    }
    pub async fn job(&self, id: &str) -> Result<Value> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!("{JOBS} WHERE j.id=?")))
            .bind(id)
            .fetch_one(self.pool())
            .await?;
        Ok(job_value(&row))
    }
    async fn register(
        &self,
        path: &Path,
        name: Option<&str>,
        recursive: bool,
        ignores: &[String],
    ) -> Result<String> {
        let path = path
            .canonicalize()
            .with_context(|| format!("Cannot open {}", path.display()))?;
        scan::compile_ignores(ignores)?;
        let id = Uuid::new_v4().to_string();
        let label = name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| path.file_name().and_then(|x| x.to_str()).unwrap_or("Root"));
        let stored:String=sqlx::query_scalar("INSERT INTO scan_roots(id,path,name,recursive,ignores,single_file) VALUES(?,?,?,?,?,?) ON CONFLICT(path) DO UPDATE SET path=excluded.path RETURNING id")
            .bind(id).bind(local_path(&path)).bind(label).bind(recursive).bind(json!(ignores).to_string()).bind(path.is_file()).fetch_one(self.pool()).await?;
        Ok(stored)
    }
    pub async fn add_root(
        &self,
        path: &Path,
        name: Option<&str>,
        recursive: bool,
        ignores: &[String],
    ) -> Result<Value> {
        ensure!(
            path.is_dir(),
            "Asset root must be an existing directory: {}",
            path.display()
        );
        ordinary_source(path)?;
        let id = self.register(path, name, recursive, ignores).await?;
        self.rescan(&id).await?;
        self.root(&id).await
    }
    pub async fn edit_root(&self, id: &str, patch: Value) -> Result<Value> {
        let _guard = self.pause_scanning().await?;
        self.require_no_pending_purge().await?;
        let old = self.root(id).await?;
        ensure!(
            old["status"] != "snapshot",
            "Shared catalog sources are fixed snapshots"
        );
        let mut merged = old.clone();
        for (key, value) in patch.as_object().context("Root patch must be an object")? {
            merged[key] = value.clone();
        }
        let ignores: Vec<String> = serde_json::from_value(merged["ignores"].clone())?;
        scan::compile_ignores(&ignores)?;
        let requested = merged["path"].as_str().context("Path required")?;
        if old["package"] == true {
            ensure!(
                merged["path"] == old["path"]
                    && merged["recursive"] == old["recursive"]
                    && merged["ignores"] == old["ignores"],
                "Manifest sources use the package's file list; reimport to change it"
            );
            sqlx::query("UPDATE scan_roots SET name=?,enabled=? WHERE id=?")
                .bind(merged["name"].as_str().context("Name required")?)
                .bind(
                    merged["enabled"]
                        .as_bool()
                        .context("Invalid enabled flag")?,
                )
                .bind(id)
                .execute(self.pool())
                .await?;
        } else {
            let (path, single) = if merged["path"] == old["path"] {
                let was_single: bool =
                    sqlx::query_scalar("SELECT single_file FROM scan_roots WHERE id=?")
                        .bind(id)
                        .fetch_one(self.pool())
                        .await?;
                (requested.to_owned(), was_single)
            } else {
                let new = Path::new(requested).canonicalize()?;
                (local_path(&new), new.is_file())
            };
            sqlx::query("UPDATE scan_roots SET name=?,path=?,recursive=?,enabled=?,ignores=?,single_file=?,signature='' WHERE id=?")
            .bind(merged["name"].as_str().context("Name required")?).bind(&path)
            .bind(merged["recursive"].as_bool().context("Invalid recursive flag")?)
            .bind(merged["enabled"].as_bool().context("Invalid enabled flag")?)
            .bind(json!(ignores).to_string()).bind(single).bind(id).execute(self.pool()).await?;
        }
        drop(_guard);
        if merged["enabled"] == true {
            self.rescan(id).await?;
        }
        self.root(id).await
    }
    pub async fn remove_root(&self, id: &str) -> Result<Value> {
        let _guard = self.pause_scanning().await?;
        self.require_no_pending_purge().await?;
        ensure!(
            self.root(id).await?["status"] != "snapshot",
            "Remove shared assets via Trash"
        );
        let mut tx = self.pool().begin().await?;
        sqlx::query("UPDATE assets SET metadata=json_set(metadata,'$.status','missing') WHERE id IN (SELECT asset_id FROM asset_files WHERE root_id=? AND role='primary' EXCEPT SELECT asset_id FROM asset_files WHERE root_id<>? AND role='primary' AND missing=0)")
            .bind(id).bind(id).execute(&mut *tx).await?;
        sqlx::query("UPDATE assets SET metadata=json_set(metadata,'$.status','missing') WHERE format='pbr' AND json_extract(metadata,'$.root_id')=?").bind(id).execute(&mut *tx).await?;
        ensure!(
            sqlx::query("DELETE FROM scan_roots WHERE id=?")
                .bind(id)
                .execute(&mut *tx)
                .await?
                .rows_affected()
                > 0,
            "Unknown root"
        );
        tx.commit().await?;
        Ok(json!({"id":id}))
    }
    pub async fn rescan(&self, id: &str) -> Result<Value> {
        let mut tx = self.pool().begin().await?;
        let job = Uuid::new_v4().to_string();
        let inserted=sqlx::query("INSERT OR IGNORE INTO scan_jobs(id,root_id,status,started) SELECT ?,id,'queued',? FROM scan_roots WHERE id=? AND enabled=1")
            .bind(&job).bind(now()).bind(id).execute(&mut *tx).await?.rows_affected();
        if inserted == 0 {
            let active: Option<String> = sqlx::query_scalar(
                "SELECT id FROM scan_jobs WHERE root_id=? AND status IN ('queued','running')",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
            tx.commit().await?;
            let active = active.context("Root missing or disabled")?;
            self.launch(id.to_owned(), active.clone());
            return self.job(&active).await;
        }
        sqlx::query("UPDATE scan_roots SET status='queued',last_job=? WHERE id=?")
            .bind(&job)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.launch(id.to_string(), job.clone());
        self.job(&job).await
    }
    fn launch(&self, root: String, job: String) {
        let this = self.clone();
        tokio::spawn(async move {
            let result = async {
                let _guard = this.pause_scanning().await?;
                this.require_no_pending_purge().await?;
                let active:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM scan_jobs WHERE id=? AND status IN ('queued','running'))")
                    .bind(&job).fetch_one(this.pool()).await?;
                if active {this.run_scan(&root, Some(&job), false).await?;}
                Ok::<(),anyhow::Error>(())
            }.await;
            if let Err(e) = result {
                let _=sqlx::query("UPDATE scan_jobs SET status='failed',errors=?,finished=? WHERE id=? AND status NOT IN ('cancelled','completed')")
                    .bind(json!([format!("{e:#}")]).to_string()).bind(now()).bind(&job).execute(this.pool()).await;
                let _=sqlx::query("UPDATE scan_roots SET status=coalesce((SELECT status FROM scan_jobs WHERE id=?),'idle') WHERE id=? AND last_job=?")
                    .bind(&job).bind(&root).bind(&job).execute(this.pool()).await;
            }
        });
    }
    pub async fn cancel_job(&self, id: &str) -> Result<Value> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("UPDATE scan_jobs SET status='cancelled',finished=? WHERE id=? AND status IN ('running','queued')").bind(now()).bind(id).execute(&mut *tx).await?;
        sqlx::query("UPDATE scan_roots SET status='cancelled' WHERE last_job=? AND EXISTS(SELECT 1 FROM scan_jobs WHERE id=? AND status='cancelled')").bind(id).bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        self.job(id).await
    }
    pub async fn index_path(&self, path: &Path, tags: &[String]) -> Result<IndexedPath> {
        let _guard = self.pause_scanning().await?;
        self.require_no_pending_purge().await?;
        let canon = path
            .canonicalize()
            .with_context(|| format!("Cannot open {}", path.display()))?;
        ordinary_source(&canon)?;
        let key = self.register(&canon, None, true, &[]).await?;
        let stats = self.run_scan(&key, None, canon.is_file()).await?;
        let ids:Vec<i64>=sqlx::query_scalar("SELECT DISTINCT asset_id FROM asset_files WHERE root_id=? AND role IN ('primary','albedo','roughness','normal','metallic') AND missing=0 AND asset_id IN (SELECT id FROM active_assets) ORDER BY asset_id")
            .bind(&key).fetch_all(self.pool()).await?;
        if !tags.is_empty() {
            let mut tx = self.pool().begin().await?;
            for tag in tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
                let canonical = crate::store::ensure_tag(&mut tx, tag).await?;
                sqlx::query("INSERT OR IGNORE INTO asset_tags(asset_id,tag,origin) SELECT DISTINCT asset_id,?,'manual' FROM asset_files WHERE root_id=? AND missing=0 AND asset_id IN (SELECT id FROM active_assets)")
                    .bind(&canonical).bind(&key).execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        Ok(IndexedPath {
            root_id: key,
            ids,
            imported: stats.added,
            updated: stats.updated,
            skipped: stats.skipped,
            errors: stats.errors,
        })
    }
    pub async fn import_path(
        &self,
        path: &Path,
        tags: &[String],
        collection: Option<&str>,
    ) -> Result<Value> {
        self.import_licensed_path(path, tags, collection, None)
            .await
    }
    pub async fn import_licensed_path(
        &self,
        path: &Path,
        tags: &[String],
        collection: Option<&str>,
        license: Option<&crate::store::License>,
    ) -> Result<Value> {
        use crate::store::{CollectionTarget, ImportMembers};
        let license = license.map(|l| l.normalized(true)).transpose()?;
        let result = self.index_path(path, tags).await?;
        if let Some(name) = collection.map(str::trim).filter(|n| !n.is_empty()) {
            self.store
                .merge_collection(
                    &CollectionTarget::Name(name.into()),
                    None,
                    &[],
                    &[ImportMembers {
                        ids: result.ids.clone(),
                        tags: vec![],
                        license,
                        from_files: true,
                    }],
                    &[],
                )
                .await?;
        } else if let Some(l) = license {
            self.store.import_asset_license(&result.ids, &l).await?;
        }
        let mut items = Vec::new();
        for id in result.ids.iter().take(200) {
            items.push(self.store.get(*id).await?);
        }
        Ok(
            json!({"items":items,"imported":result.imported,"updated":result.updated,"skipped":result.skipped,"total":result.ids.len(),"errors":result.errors,"rootId":result.root_id}),
        )
    }
    pub async fn files(&self, id: i64) -> Result<Value> {
        asset_files(&self.store, id).await
    }
    pub async fn relations(&self, id: i64) -> Result<Value> {
        asset_relations(&self.store, id).await
    }
    pub async fn project_assets(&self, id: i64, offset: usize, limit: usize) -> Result<Value> {
        project_assets(&self.store, id, offset, limit).await
    }
}
