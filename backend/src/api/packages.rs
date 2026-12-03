use super::*;
use crate::imports::{self, MAX_ZIP_BYTES, PackageInput};
use axum::http::HeaderMap;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/import/package", post(upload_zip))
        .route("/api/import/package/path", post(local_package))
}

async fn local_package(State(s): Data, Json(input): Json<PackageInput>) -> Payload {
    if !input.path.is_absolute() {
        return Err(ApiError::bad("需要服务端绝对路径"));
    }
    let path = tokio::fs::canonicalize(input.path).await?;
    if path.starts_with(tokio::fs::canonicalize(&s.data_dir).await?)
        || !(path.is_dir() || path.is_file())
    {
        return Err(ApiError::bad("请选择数据目录以外的文件夹或 ZIP"));
    }
    Ok(Json(
        imports::import_package(&s, path, input.manifest).await?,
    ))
}

async fn upload_zip(State(s): Data, headers: HeaderMap, mut body: Body) -> Payload {
    let too_large = || ApiError(StatusCode::PAYLOAD_TOO_LARGE, "ZIP 不能超过 128 MiB".into());
    if headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .is_some_and(|n| n > MAX_ZIP_BYTES)
    {
        return Err(too_large());
    }
    // No filenames from HTTP headers, no base64 buffer. TempPath removes incomplete uploads.
    let (file, path) = tempfile::NamedTempFile::new_in(&s.data_dir)?.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let mut size = 0u64;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| ApiError::bad(e.to_string()))?;
        if let Ok(chunk) = frame.into_data() {
            size += chunk.len() as u64;
            if size > MAX_ZIP_BYTES {
                return Err(too_large());
            }
            file.write_all(&chunk).await?;
        }
    }
    file.flush().await?;
    drop(file);
    Ok(Json(
        imports::import_package(&s, path.to_path_buf(), None).await?,
    ))
}
