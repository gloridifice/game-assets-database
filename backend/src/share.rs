mod apply;
mod export;
mod format;
mod http;

pub(crate) use http::routes;

use std::{
    fs::OpenOptions,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};
use tokio::{fs, runtime::Handle};
use uuid::Uuid;

use crate::{AppState, store::Store};
use format::{Location, Manifest, MissingFile, UnsupportedVersion};

const DAY: i64 = 24 * 60 * 60;
pub(crate) const MAX_CHUNK: i64 = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub(super) enum RequestError {
    #[error("Unknown share task")]
    NotFound,
    #[error("Share files have expired")]
    Expired,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("{0}")]
    Conflict(&'static str),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportInput {
    pub filename: String,
    pub size: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Confirm {
    pub preview_revision: String,
}

#[derive(Serialize)]
pub(crate) struct Job {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub filename: String,
    pub size: Option<i64>,
    pub offset: i64,
    created_at: i64,
    updated_at: i64,
    pub expires_at: Option<i64>,
    done: i64,
    total: Option<i64>,
    unit: Option<String>,
    preview: Option<Value>,
    pub preview_revision: Option<String>,
    result: Option<Value>,
    error: Option<Value>,
}

impl Job {
    fn row(r: SqliteRow) -> Result<Self> {
        let value = |key| -> Result<_> {
            r.try_get::<Option<String>, _>(key)?
                .map(|s| serde_json::from_str(&s).map_err(Into::into))
                .transpose()
        };
        Ok(Self {
            id: r.get("id"),
            kind: r.get("kind"),
            status: r.get("status"),
            filename: r.get("filename"),
            size: r.get("size"),
            offset: r.get("offset"),
            created_at: r.get("created_at"),
            updated_at: r.get("updated_at"),
            expires_at: r.get("expires_at"),
            done: r.get("done"),
            total: r.get("total"),
            unit: r.get("unit"),
            preview: value("preview")?,
            preview_revision: r.get("preview_revision"),
            result: value("result")?,
            error: value("error")?,
        })
    }
    fn expired(&self) -> bool {
        self.expires_at.is_some_and(|t| t <= now()) || self.status == "expired"
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub(crate) async fn create_import(store: &Store, input: ImportInput) -> Result<Job> {
    let filename = input.filename.trim();
    if !(1..=512).contains(&filename.len()) || input.size <= 0 {
        return Err(
            RequestError::Invalid("Specify a ZIP filename and positive byte length").into(),
        );
    }
    let row = sqlx::query("INSERT INTO share_jobs(id,kind,status,filename,size,expires_at,total,unit) VALUES(?,'import','uploading',?,?,unixepoch()+?,?,'bytes') RETURNING *")
        .bind(Uuid::new_v4().to_string()).bind(filename).bind(input.size).bind(DAY).bind(input.size).fetch_one(&store.pool).await?;
    Job::row(row)
}

async fn create_export(store: &Store) -> Result<Job> {
    let id = Uuid::new_v4().to_string();
    let row=sqlx::query("INSERT INTO share_jobs(id,kind,status,filename) VALUES(?,'export','queued_export',?) RETURNING *")
        .bind(&id).bind(format!("asset-atlas-{}.zip",&id[..8])).fetch_one(&store.pool).await?;
    Job::row(row)
}

async fn get(store: &Store, id: &str) -> Result<Job> {
    let row = sqlx::query("SELECT * FROM share_jobs WHERE id=?")
        .bind(id)
        .fetch_optional(&store.pool)
        .await?
        .ok_or(RequestError::NotFound)?;
    Job::row(row)
}

pub(crate) async fn import_job(store: &Store, id: &str) -> Result<Job> {
    let job = get(store, id).await?;
    if job.kind != "import" {
        return Err(RequestError::NotFound.into());
    }
    Ok(job)
}

pub(crate) async fn confirm(store: &Store, id: &str, input: Confirm) -> Result<Job> {
    let row = sqlx::query("UPDATE share_jobs SET status='queued_import',expires_at=NULL,done=0,total=NULL,unit=NULL,updated_at=unixepoch() WHERE id=? AND kind='import' AND status='awaiting_confirmation' AND expires_at>unixepoch() AND preview_revision=? RETURNING *")
        .bind(id).bind(&input.preview_revision).fetch_optional(&store.pool).await?;
    if let Some(row) = row {
        return Job::row(row);
    }
    let job = import_job(store, id).await?;
    if job.expired() {
        return Err(RequestError::Expired.into());
    }
    if job.preview_revision.as_deref() == Some(&input.preview_revision)
        && matches!(
            job.status.as_str(),
            "queued_import" | "importing" | "succeeded" | "already_imported"
        )
    {
        return Ok(job);
    }
    Err(RequestError::Conflict("Confirm the current import preview first").into())
}

fn work(data: &Path, id: &str) -> PathBuf {
    data.join("share-work").join(id)
}
fn originals(data: &Path, id: &str) -> PathBuf {
    data.join("uploads/catalog-shares").join(id)
}

pub(crate) fn start(state: AppState) -> Result<()> {
    let locks = state.data_dir.join("locks");
    std::fs::create_dir_all(&locks)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(locks.join("catalog-share.lock"))?;
    lock.try_lock()
        .context("Another Web server owns the catalog sharing worker")?;
    tokio::spawn(async move {
        let _lock = lock;
        let mut next_clean = Instant::now();
        loop {
            if Instant::now() >= next_clean {
                if let Err(e) = expire(&state).await {
                    eprintln!("Catalog share cleanup: {e:#}");
                }
                next_clean = Instant::now() + Duration::from_secs(30);
            }
            match run_next(&state).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => eprintln!("Catalog share worker: {e:#}"),
            }
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    });
    Ok(())
}

async fn run_next(s: &AppState) -> Result<bool> {
    // Running phases are also claimable: only one serve owns this worker, so a
    // running row encountered here means the prior phase stopped before saving its result.
    let Some(row)=sqlx::query("UPDATE share_jobs SET status=CASE status WHEN 'queued_export' THEN 'exporting' WHEN 'queued_validation' THEN 'validating' WHEN 'queued_import' THEN 'importing' ELSE status END,done=0,total=NULL,unit=NULL,updated_at=unixepoch() WHERE id=(SELECT id FROM share_jobs WHERE status IN ('queued_export','exporting','queued_validation','validating','queued_import','importing') ORDER BY updated_at,id LIMIT 1) RETURNING *")
        .fetch_optional(&s.store.pool).await? else {return Ok(false);};
    let job = Job::row(row)?;
    let dir = work(&s.data_dir, &job.id);
    let worked = match job.status.as_str() {
        "exporting" => run_export(s, &job, &dir).await,
        "validating" => run_validation(s, &job, &dir).await,
        "importing" => run_import(s, &job, &dir).await,
        _ => unreachable!(),
    };
    if let Err(e) = worked {
        // If a commit reported an ambiguous I/O error, check the durable result
        // before removing published bytes or changing state.
        if job.status == "importing" {
            let _lock = s.indexer.pause_scanning().await?;
            let committed: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM share_receipts WHERE job_id=?)")
                    .bind(&job.id)
                    .fetch_one(&s.store.pool)
                    .await?;
            if committed {
                return Ok(true);
            }
            remove_tree(&originals(&s.data_dir, &job.id)).await?;
        }
        let code = if e.is::<MissingFile>() {
            "missing_file"
        } else if e.is::<UnsupportedVersion>() {
            "unsupported_version"
        } else if job.status == "validating"
            && !e.is::<sqlx::Error>()
            && e.downcast_ref::<std::io::Error>().is_none_or(|error| {
                matches!(
                    error.kind(),
                    std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof
                )
            })
        {
            "invalid_zip"
        } else {
            "io_error"
        };
        sqlx::query("UPDATE share_jobs SET status='failed',error=?,expires_at=NULL,updated_at=unixepoch() WHERE id=? AND status=?")
            .bind(json!({"code":code,"message":format!("{e:#}")}).to_string()).bind(&job.id).bind(&job.status).execute(&s.store.pool).await?;
    }
    // Retain validated ZIP and staging until confirmation or expiry. Otherwise
    // keep the outcome, not the temporary bytes (export downloads are separate).
    let retain = match get(&s.store, &job.id).await {
        Ok(j) => {
            matches!(j.status.as_str(), "awaiting_confirmation" | "queued_import")
                || j.kind == "export" && j.status == "succeeded"
        }
        Err(e)
            if matches!(
                e.downcast_ref::<RequestError>(),
                Some(RequestError::NotFound)
            ) =>
        {
            false
        }
        Err(e) => return Err(e),
    };
    if !retain {
        remove_tree(&dir).await?;
    }
    Ok(true)
}

fn progress(
    pool: SqlitePool,
    id: String,
    status: &'static str,
) -> impl Fn(u64, u64) + Send + 'static {
    let runtime = Handle::current();
    let last = std::sync::Mutex::new(None::<Instant>);
    move |done, total| {
        let mut last = last.lock().unwrap();
        if done != total && last.is_some_and(|t| t.elapsed() < Duration::from_millis(350)) {
            return;
        }
        *last = Some(Instant::now());
        let _ = runtime.block_on(
            sqlx::query(
                "UPDATE share_jobs SET done=?,total=?,unit='files' WHERE id=? AND status=?",
            )
            .bind(done as i64)
            .bind(total as i64)
            .bind(&id)
            .bind(status)
            .execute(&pool),
        );
    }
}

async fn run_export(s: &AppState, job: &Job, dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).await?;
    let partial = dir.join("export.partial");
    let zip = dir.join("export.zip");
    remove_file(&zip).await?;
    let size = export::write(
        &s.store.pool,
        &job.id,
        partial.clone(),
        progress(s.store.pool.clone(), job.id.clone(), "exporting"),
    )
    .await?;
    fs::rename(partial, zip).await?;
    sqlx::query("UPDATE share_jobs SET status='succeeded',size=?,result=?,expires_at=unixepoch()+?,updated_at=unixepoch() WHERE id=? AND status='exporting'")
        .bind(size as i64).bind(json!({"download_path":format!("/api/share/jobs/{}/download",job.id)}).to_string()).bind(DAY).bind(&job.id).execute(&s.store.pool).await?;
    Ok(())
}

async fn stage(s: &AppState, job: &Job, dir: &Path) -> Result<Manifest> {
    let stage = dir.join("stage");
    remove_tree(&stage).await?;
    let zip = dir.join("upload.zip");
    let p = progress(
        s.store.pool.clone(),
        job.id.clone(),
        if job.status == "validating" {
            "validating"
        } else {
            "importing"
        },
    );
    tokio::task::spawn_blocking(move || {
        let manifest = format::unpack(&zip, &stage, p)?;
        for a in &manifest.assets {
            let directory = match &a.location {
                Some(Location::Directory(p)) => Some(stage.join("originals").join(p)),
                Some(Location::Material(p)) => {
                    stage.join("originals").join(p).parent().map(Path::to_owned)
                }
                _ => None,
            };
            if let Some(p) = directory {
                std::fs::create_dir_all(p)?;
            }
        }
        let file = std::fs::File::create(stage.join("verified.json"))?;
        use std::io::Write;
        let mut writer = std::io::BufWriter::new(file);
        serde_json::to_writer(&mut writer, &manifest)?;
        writer.flush()?;
        Ok(manifest)
    })
    .await?
}

async fn existing(db: &mut SqliteConnection, package: &str) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT result FROM share_receipts WHERE package_id=?")
            .bind(package)
            .fetch_optional(db)
            .await?,
    )
}

async fn already(db: &mut SqliteConnection, job: &Job, receipt: &str) -> Result<()> {
    sqlx::query("UPDATE share_jobs SET status='already_imported',result=?,expires_at=NULL,updated_at=unixepoch() WHERE id=? AND status=?")
        .bind(receipt).bind(&job.id).bind(&job.status).execute(db).await?;
    Ok(())
}

async fn wait_for_confirmation(
    db: &mut SqliteConnection,
    job: &Job,
    preview: &Value,
) -> Result<()> {
    sqlx::query("UPDATE share_jobs SET status='awaiting_confirmation',preview=?,preview_revision=?,expires_at=unixepoch()+?,updated_at=unixepoch() WHERE id=? AND status=?")
        .bind(preview.to_string()).bind(Uuid::new_v4().to_string()).bind(DAY).bind(&job.id).bind(&job.status).execute(db).await?;
    Ok(())
}

async fn run_validation(s: &AppState, job: &Job, dir: &Path) -> Result<()> {
    let m = stage(s, job, dir).await?;
    let mut tx = s.store.pool.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(r) = existing(&mut tx, &m.package_id.0).await? {
        already(&mut tx, job, &r).await?;
    } else {
        let preview = apply::plan(&mut tx, &m).await?.preview(&m)?;
        wait_for_confirmation(&mut tx, job, &preview).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn run_import(s: &AppState, job: &Job, dir: &Path) -> Result<()> {
    let destination = originals(&s.data_dir, &job.id);
    let staged = dir.join("stage");
    let payload = staged.join("originals");
    let published = fs::try_exists(&destination).await?;
    if published {
        let _lock = s.indexer.pause_scanning().await?;
        let committed: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM share_receipts WHERE job_id=?)")
                .bind(&job.id)
                .fetch_one(&s.store.pool)
                .await?;
        if committed {
            return Ok(());
        }
        remove_tree(&destination).await?;
    }
    let m = if !fs::try_exists(&payload).await? {
        stage(s, job, dir).await?
    } else {
        let manifest = staged.join("verified.json");
        tokio::task::spawn_blocking(move || -> Result<Manifest> {
            Ok(serde_json::from_reader(std::io::BufReader::new(
                std::fs::File::open(manifest)?,
            ))?)
        })
        .await??
    };
    let _lock = s.indexer.pause_scanning().await?;
    s.indexer.require_no_pending_purge().await?;
    let mut tx = s.store.pool.begin_with("BEGIN IMMEDIATE").await?;
    let live: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM share_jobs WHERE id=? AND status='importing')",
    )
    .bind(&job.id)
    .fetch_one(&mut *tx)
    .await?;
    if !live {
        return Ok(());
    }
    if let Some(r) = existing(&mut tx, &m.package_id.0).await? {
        already(&mut tx, job, &r).await?;
        tx.commit().await?;
        return Ok(());
    }
    let plan = apply::plan(&mut tx, &m).await?;
    let preview = plan.preview(&m)?;
    if job.preview.as_ref() != Some(&preview) {
        wait_for_confirmation(&mut tx, job, &preview).await?;
        tx.commit().await?;
        return Ok(());
    }
    fs::create_dir_all(destination.parent().context("Invalid share destination")?).await?;
    fs::rename(payload, &destination).await?;
    let mut result = apply::publish(&mut tx, &m, &plan, &staged, &destination).await?;
    result["job_id"] = json!(job.id);
    let result = result.to_string();
    sqlx::query("INSERT INTO share_receipts VALUES(?,?,?)")
        .bind(m.package_id.0)
        .bind(&job.id)
        .bind(&result)
        .execute(&mut *tx)
        .await?;
    let written=sqlx::query("UPDATE share_jobs SET status='succeeded',result=?,expires_at=NULL,updated_at=unixepoch() WHERE id=? AND status='importing'").bind(result).bind(&job.id).execute(&mut *tx).await?.rows_affected();
    ensure!(written == 1, "Share task was removed before commit");
    tx.commit().await?;
    Ok(())
}

async fn expire(s: &AppState) -> Result<()> {
    let base = s.data_dir.join("share-work");
    let mut entries = match fs::read_dir(&base).await {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        let Some(id) = entry
            .file_name()
            .to_str()
            .filter(|n| Uuid::parse_str(n).is_ok())
            .map(str::to_owned)
        else {
            continue;
        };
        let _upload = http::lock_upload(&id).await;
        sqlx::query("UPDATE share_jobs SET status='expired',updated_at=unixepoch() WHERE id=? AND expires_at<=unixepoch() AND status IN ('uploading','awaiting_confirmation','succeeded')").bind(&id).execute(&s.store.pool).await?;
        let keep:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM share_jobs WHERE id=? AND status NOT IN ('expired','failed','already_imported') AND (kind='export' OR status<>'succeeded'))")
            .bind(&id).fetch_one(&s.store.pool).await?;
        if !keep {
            remove_tree(&entry.path()).await?;
        }
    }
    // Uploads can expire before their first chunk created a work directory.
    sqlx::query("UPDATE share_jobs SET status='expired',updated_at=unixepoch() WHERE status='uploading' AND expires_at<=unixepoch()").execute(&s.store.pool).await?;
    Ok(())
}

async fn remove_tree(path: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(path).await {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}
async fn remove_file(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path).await {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}
