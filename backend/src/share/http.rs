use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::LazyLock,
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use http_body_util::BodyExt;
use tokio::{
    io::{AsyncSeekExt, AsyncWriteExt},
    sync::{Mutex, MutexGuard},
};
use tower_http::services::ServeFile;

use super::{Confirm, DAY, ImportInput, Job, MAX_CHUNK, RequestError};
use crate::{AppState, api::ApiError};

const OFFSET: &str = "upload-offset";
static UPLOAD_LOCKS: LazyLock<[Mutex<()>; 64]> =
    LazyLock::new(|| std::array::from_fn(|_| Mutex::new(())));

pub(super) async fn lock_upload(id: &str) -> MutexGuard<'static, ()> {
    let mut hash = DefaultHasher::new();
    id.hash(&mut hash);
    UPLOAD_LOCKS[hash.finish() as usize % UPLOAD_LOCKS.len()]
        .lock()
        .await
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/share/exports", post(export))
        .route("/api/share/imports", post(import))
        .route("/api/share/jobs", get(list))
        .route("/api/share/jobs/{id}", get(job))
        .route("/api/share/jobs/{id}/confirm", post(confirm))
        .route("/api/share/jobs/{id}/upload", put(upload))
        .route("/api/share/jobs/{id}/download", get(download))
}

async fn export(State(s): State<AppState>) -> Result<(StatusCode, Json<Job>), ApiError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(super::create_export(&s.store).await?),
    ))
}
async fn import(
    State(s): State<AppState>,
    Json(input): Json<ImportInput>,
) -> Result<(StatusCode, Json<Job>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(super::create_import(&s.store, input).await?),
    ))
}
async fn list(State(s): State<AppState>) -> Result<Json<Vec<Job>>, ApiError> {
    let rows = sqlx::query("SELECT * FROM share_jobs ORDER BY created_at DESC,rowid DESC")
        .fetch_all(&s.store.pool)
        .await
        .map_err(anyhow::Error::from)?;
    Ok(Json(
        rows.into_iter()
            .map(Job::row)
            .collect::<anyhow::Result<_>>()?,
    ))
}
async fn job(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Job>, ApiError> {
    Ok(Json(super::get(&s.store, &id).await?))
}
async fn confirm(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<Confirm>,
) -> Result<(StatusCode, Json<Job>), ApiError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(super::confirm(&s.store, &id, input).await?),
    ))
}

async fn upload(
    State(s): State<AppState>,
    Path(id): Path<String>,
    request: Request,
) -> Result<Response, ApiError> {
    let headers = request.headers();
    let number = |key: &str| {
        headers
            .get(key)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok())
            .ok_or_else(|| ApiError::bad(format!("Missing or invalid {key}")))
    };
    let offset = number(OFFSET)?;
    let length = number("content-length")?;
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/octet-stream")
        || offset < 0
        || length <= 0
    {
        return Err(ApiError::bad(
            "Send a nonempty application/octet-stream chunk with the upload offset",
        ));
    }
    if length > MAX_CHUNK {
        return Err(ApiError::with_status(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Upload chunks may not exceed 8 MiB",
        ));
    }
    let _guard = lock_upload(&id).await;
    let job = super::import_job(&s.store, &id).await?;
    if job.expired() {
        return Err(anyhow::Error::from(RequestError::Expired).into());
    }
    if offset != job.offset {
        let mut response = ApiError::with_status(
            StatusCode::CONFLICT,
            "Upload offset does not match the saved offset",
        )
        .into_response();
        response
            .headers_mut()
            .insert(OFFSET, HeaderValue::from(job.offset));
        return Ok(response);
    }
    if job.status != "uploading" {
        return Err(anyhow::Error::from(RequestError::Conflict(
            "This task is not accepting an upload",
        ))
        .into());
    }
    let total = job
        .size
        .ok_or_else(|| ApiError::bad("The upload has no declared file size"))?;
    let next = offset
        .checked_add(length)
        .filter(|n| *n <= total)
        .ok_or_else(|| ApiError::bad("Chunk exceeds the declared ZIP size"))?;
    let work = super::work(&s.data_dir, &id);
    tokio::fs::create_dir_all(&work).await?;
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(work.join("upload.zip"))
        .await?;
    if file.metadata().await?.len() < offset as u64 {
        return Err(ApiError::with_status(
            StatusCode::CONFLICT,
            "Saved upload file is missing bytes; start a new task",
        ));
    }
    file.set_len(offset as u64).await?;
    file.seek(std::io::SeekFrom::Start(offset as u64)).await?;
    let mut body = request.into_body();
    let mut remaining = length;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| ApiError::bad(e.to_string()))?;
        if let Ok(bytes) = frame.into_data() {
            remaining -= bytes.len() as i64;
            if remaining < 0 {
                return Err(ApiError::bad("Chunk is larger than Content-Length"));
            }
            file.write_all(&bytes).await?;
        }
    }
    if remaining != 0 {
        return Err(ApiError::bad("Incomplete upload chunk"));
    }
    file.sync_data().await?;
    let final_chunk = next == total;
    let updated=sqlx::query("UPDATE share_jobs SET offset=?,done=?,status=?,expires_at=?,updated_at=unixepoch() WHERE id=? AND status='uploading' AND offset=?")
        .bind(next).bind(next).bind(if final_chunk {"queued_validation"}else{"uploading"}).bind((!final_chunk).then(||super::now()+DAY)).bind(&id).bind(offset)
        .execute(&s.store.pool).await.map_err(anyhow::Error::from)?.rows_affected();
    if updated != 1 {
        return Err(ApiError::with_status(
            StatusCode::CONFLICT,
            "Upload task changed; check the task status",
        ));
    }
    Ok((StatusCode::NO_CONTENT, [(OFFSET, HeaderValue::from(next))]).into_response())
}

async fn download(
    State(s): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Result<Response, ApiError> {
    let job = super::get(&s.store, &id).await?;
    if job.kind != "export" {
        return Err(anyhow::Error::from(RequestError::NotFound).into());
    }
    if job.expired() {
        return Err(anyhow::Error::from(RequestError::Expired).into());
    }
    if job.status != "succeeded" {
        return Err(anyhow::Error::from(RequestError::Conflict("Export is not ready")).into());
    }
    let file = super::work(&s.data_dir, &job.id).join("export.zip");
    let mut response = ServeFile::new(&file).try_call(req).await?.map(Body::new);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{}\"", job.filename))
            .map_err(anyhow::Error::from)?,
    );
    Ok(response)
}
