use std::{
    collections::HashMap,
    io,
    path::{Path as FsPath, PathBuf},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, Request, State},
    http::{HeaderValue, StatusCode, Uri, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tower_http::services::ServeFile;
use uuid::Uuid;

use crate::{
    AppState,
    store::{self, AssetPatch, BatchEdit, SearchQuery, TagInfo},
};

type ApiResult<T> = Result<T, ApiError>;
type Data = State<AppState>;
type Payload = ApiResult<Json<Value>>;

mod collections;
mod packages;
#[cfg(test)]
mod tests;
mod trash;

#[derive(Debug)]
pub(crate) struct ApiError(StatusCode, String);

impl ApiError {
    pub(crate) fn with_status(status: StatusCode, message: impl Into<String>) -> Self {
        Self(status, message.into())
    }

    pub(crate) fn bad(message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, message.into())
    }
    fn missing() -> Self {
        Self(StatusCode::NOT_FOUND, "未找到该资源".to_owned())
    }
}

fn store_status(err: &store::Error) -> StatusCode {
    match err {
        store::Error::Invalid(_) => StatusCode::BAD_REQUEST,
        store::Error::NotFound => StatusCode::NOT_FOUND,
        store::Error::Conflict(_) => StatusCode::CONFLICT,
        store::Error::Io(error) => io_status(error),
        store::Error::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl From<store::Error> for ApiError {
    fn from(err: store::Error) -> Self {
        Self(store_status(&err), err.to_string())
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(err: anyhow::Error) -> Self {
        let status = if err.is::<crate::cover::TooLarge>() {
            StatusCode::PAYLOAD_TOO_LARGE
        } else if let Some(error) = err.downcast_ref::<crate::share::RequestError>() {
            use crate::share::RequestError::*;
            match error {
                NotFound => StatusCode::NOT_FOUND,
                Expired => StatusCode::GONE,
                Invalid(_) => StatusCode::BAD_REQUEST,
                Conflict(_) => StatusCode::CONFLICT,
            }
        } else if let Some(error) = err.downcast_ref::<store::Error>() {
            store_status(error)
        } else if let Some(error) = err.downcast_ref::<sqlx::Error>() {
            match error {
                sqlx::Error::RowNotFound => StatusCode::NOT_FOUND,
                sqlx::Error::Database(detail) if detail.is_unique_violation() => {
                    StatusCode::CONFLICT
                }
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            }
        } else if let Some(error) = err.downcast_ref::<io::Error>() {
            io_status(error)
        } else {
            StatusCode::BAD_REQUEST
        };
        Self(status, format!("{err:#}"))
    }
}

fn io_status(error: &io::Error) -> StatusCode {
    match error.kind() {
        io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl From<io::Error> for ApiError {
    fn from(err: io::Error) -> Self {
        Self(io_status(&err), err.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

pub(crate) async fn check_browser_origin(req: Request, next: Next) -> Response {
    if let Some(origin) = req.headers().get(header::ORIGIN) {
        let origin = origin.to_str().ok().and_then(|url| url.parse::<Uri>().ok());
        let authority = origin.as_ref().and_then(Uri::authority).map(|a| a.as_str());
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok());
        let loopback = |addr: &str| {
            addr.parse::<axum::http::uri::Authority>()
                .is_ok_and(|a| matches!(a.host(), "localhost" | "127.0.0.1" | "[::1]"))
        };
        if !matches!((authority,host), (Some(a),Some(h)) if a.eq_ignore_ascii_case(h) || (loopback(a) && loopback(h)))
        {
            return ApiError(StatusCode::FORBIDDEN, "浏览器来源与服务地址不匹配".into())
                .into_response();
        }
    }
    next.run(req).await
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/health",
            get(|| async { Json(json!({"status":"ok"})) }),
        )
        .route(
            "/api/licenses",
            get(|| async { Json(store::license_catalog()) }),
        )
        .route(
            "/api/assets/{id}/download",
            get(|State(s): Data, Path(id): Path<i64>| async move {
                zip_response(
                    crate::imports::asset_zip(&s.store, id).await?.file,
                    format!("asset-{id}.zip"),
                )
            }),
        )
        .route(
            "/api/collections/{id}/download",
            get(|State(s): Data, Path(id): Path<i64>| async move {
                zip_response(
                    crate::imports::download_zip(&s.store, id).await?.file,
                    format!("collection-{id}.zip"),
                )
            }),
        )
        .route("/api/stats", get(stats))
        .route("/api/assets", get(list_assets))
        .route("/api/assets/search", post(search))
        .route("/api/search", post(search))
        .route(
            "/api/assets/{id}",
            get(asset).patch(edit_asset).delete(delete_asset),
        )
        .route("/api/assets/{id}/rating", patch(rating).put(rating))
        .route("/api/assets/tags/batch", post(batch))
        .route("/api/assets/batch", patch(batch).post(batch))
        .route("/api/assets/{id}/file", get(file))
        .route("/api/assets/{id}/model-glb", get(model_glb_file))
        .route("/api/assets/{id}/model-glb/status", get(model_glb_status))
        .route("/api/assets/{id}/model-glb/retry", post(model_glb_retry))
        .route("/api/assets/{id}/content/{*path}", get(content))
        .route("/api/assets/{id}/files/{*path}", get(content))
        .route("/api/assets/{id}/preview", get(file))
        .route("/api/assets/{id}/thumbnail", get(thumbnail))
        .route("/api/assets/{id}/files", get(files))
        .route("/api/assets/{id}/package", get(package_entries))
        .route(
            "/api/assets/{id}/relations",
            get(relations).post(add_relation).delete(remove_relation),
        )
        .route("/api/assets/{id}/relink", post(relink))
        .route("/api/projects", get(projects))
        .route("/api/projects/{id}", get(project))
        .route("/api/projects/{id}/assets", get(project_assets))
        .merge(collections::routes())
        .merge(trash::routes())
        .route(
            "/api/tags",
            get(tags).post(put_tag).patch(edit_tag).delete(delete_tag),
        )
        .route("/api/saved-queries", get(saved_queries).post(save_query))
        .route(
            "/api/saved-queries/{id}",
            patch(edit_query).delete(delete_query),
        )
        .route("/api/roots", get(roots).post(add_root))
        .route(
            "/api/roots/{id}",
            get(root).patch(edit_root).delete(remove_root),
        )
        .route("/api/roots/{id}/rescan", post(rescan))
        .route("/api/index/jobs", get(jobs).post(start_job))
        .route("/api/jobs/{id}", get(job))
        .route("/api/index/jobs/{id}", get(job))
        .route("/api/index/jobs/{id}/cancel", post(cancel_job))
        .route("/api/import/path", post(import_path))
        .route("/api/import/file", post(upload))
        .merge(packages::routes())
        .route(
            "/api/{*rest}",
            axum::routing::any(|| async { ApiError::missing() }),
        )
}

fn zip_response(mut file: std::fs::File, filename: String) -> ApiResult<Response> {
    use std::io::Seek;
    file.rewind()?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        Body::from_stream(tokio_util::io::ReaderStream::new(
            tokio::fs::File::from_std(file),
        )),
    )
        .into_response())
}

async fn stats(State(s): Data) -> Payload {
    Ok(Json(json!(s.store.stats().await?)))
}

async fn search(State(s): Data, Json(query): Json<SearchQuery>) -> Payload {
    Ok(Json(json!(s.store.search(query).await?)))
}

async fn list_assets(State(s): Data, Query(params): Query<HashMap<String, String>>) -> Payload {
    let mut values = serde_json::Map::new();
    for (key, val) in params {
        let parsed = match key.as_str() {
            "kinds" | "tags_all" | "tags_any" | "tags_not" => {
                json!(val.split(',').filter(|v| !v.is_empty()).collect::<Vec<_>>())
            }
            "page" | "page_size" | "min_rating" | "max_rating" | "project_id" | "collection_id" => {
                json!(
                    val.parse::<u64>()
                        .map_err(|_| ApiError::bad(format!("invalid {key}")))?
                )
            }
            "favorite" | "include_descendants" => json!(
                val.parse::<bool>()
                    .map_err(|_| ApiError::bad(format!("invalid {key}")))?
            ),
            _ => json!(val),
        };
        values.insert(key, parsed);
    }
    let query =
        serde_json::from_value(Value::Object(values)).map_err(|e| ApiError::bad(e.to_string()))?;
    Ok(Json(json!(s.store.search(query).await?)))
}

async fn asset(State(s): Data, Path(id): Path<i64>) -> Payload {
    let asset = s.store.get(id).await?;
    let is_model = asset.kind == "model";
    let mut value = json!(asset);
    if is_model {
        value["model_glb"] = json!(model_glb(&s, id).await?.0);
    }
    Ok(Json(value))
}

async fn model_glb(
    s: &AppState,
    id: i64,
) -> ApiResult<(crate::model_glb::Status, Option<crate::model_glb::Artifact>)> {
    s.store.require_active_asset(id).await?;
    let mut conn = s.store.pool.begin().await.map_err(anyhow::Error::from)?;
    Ok(crate::model_glb::status(&mut conn, &s.data_dir, id).await?)
}

async fn model_glb_status(State(s): Data, Path(id): Path<i64>) -> Payload {
    Ok(Json(json!(model_glb(&s, id).await?.0)))
}

async fn model_glb_retry(State(s): Data, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    crate::model_glb::retry(&s.store.pool, &s.data_dir, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn model_glb_file(State(s): Data, Path(id): Path<i64>, req: Request) -> ApiResult<Response> {
    let (_, artifact) = model_glb(&s, id).await?;
    let file = artifact.ok_or_else(ApiError::missing)?;
    let mut response = serve_asset_file(file.path, req, false).await?;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("model/gltf-binary"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

async fn edit_asset(State(s): Data, Path(id): Path<i64>, Json(mut value): Json<Value>) -> Payload {
    let fields = value
        .as_object_mut()
        .ok_or_else(|| ApiError::bad("需要资产编辑字段"))?;
    for field in fields.keys() {
        if !matches!(
            field.as_str(),
            "name"
                | "kind"
                | "description"
                | "rating"
                | "rating_comment"
                | "comment"
                | "favorite"
                | "tags"
                | "collections"
                | "status"
                | "review_status"
                | "license"
                | "inherit_license"
                | "license_source"
                | "source"
        ) {
            return Err(ApiError::bad(format!("字段 {field} 无法在此编辑")));
        }
    }
    legacy_license(fields);
    if fields.get("rating") == Some(&Value::Null) {
        fields.insert("rating".into(), json!(0));
    }
    if let Some(comment) = fields.remove("comment") {
        fields.insert("rating_comment".into(), comment);
    }
    if let Some(status) = fields.remove("status") {
        fields.insert("review_status".into(), status);
    }
    let patch: AssetPatch =
        serde_json::from_value(value).map_err(|e| ApiError::bad(e.to_string()))?;
    Ok(Json(json!(s.store.update(id, patch).await?)))
}

async fn rating(state: Data, id: Path<i64>, value: Json<Value>) -> Payload {
    if value.get("rating").is_none() {
        return Err(ApiError::bad("缺少 rating 字段"));
    }
    edit_asset(state, id, value).await
}

async fn delete_asset(State(s): Data, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    s.store.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn legacy_license(fields: &mut serde_json::Map<String, Value>) {
    if fields.get("license").is_some_and(Value::is_string)
        && let Some(v) = fields.remove("license")
    {
        fields.insert("legacy_license".into(), v);
    }
}

async fn batch(State(s): Data, Json(mut value): Json<Value>) -> Payload {
    if let Some(fields) = value.as_object_mut() {
        legacy_license(fields);
        for (k, to) in [("add", "add_tags"), ("remove", "remove_tags")] {
            if let Some(v) = fields.remove(k) {
                fields.insert(to.into(), v);
            }
        }
    }
    let edit: BatchEdit =
        serde_json::from_value(value).map_err(|e| ApiError::bad(e.to_string()))?;
    Ok(Json(json!({"updated":s.store.batch_edit(edit).await?})))
}

async fn tags(State(s): Data) -> Payload {
    Ok(Json(json!(s.store.tags().await?)))
}

async fn put_tag(State(s): Data, Json(info): Json<TagInfo>) -> Payload {
    s.store.put_tag(info).await?;
    Ok(Json(json!({"saved":true})))
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct TagPatch {
    name: String,
    new_name: Option<String>,
    description: Option<String>,
    color: Option<String>,
    aliases: Option<Vec<String>>,
}

async fn edit_tag(State(s): Data, Json(tag): Json<TagPatch>) -> Payload {
    s.store
        .patch_tag(
            &tag.name,
            tag.new_name.as_deref(),
            tag.color.as_deref(),
            tag.description.as_deref(),
            tag.aliases.as_deref(),
        )
        .await?;
    Ok(Json(json!({"saved":true})))
}

async fn delete_tag(State(s): Data, Json(tag): Json<Named>) -> ApiResult<StatusCode> {
    s.store.remove_tag(&tag.name).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn saved_queries(State(s): Data) -> Payload {
    Ok(Json(json!(s.store.saved_queries().await?)))
}

#[derive(Deserialize)]
struct SaveQuery {
    name: String,
    query: SearchQuery,
}

async fn save_query(State(s): Data, Json(query): Json<SaveQuery>) -> Payload {
    Ok(Json(json!(
        s.store.save_query(&query.name, query.query).await?
    )))
}

async fn edit_query(State(s): Data, Path(id): Path<i64>, Json(query): Json<SaveQuery>) -> Payload {
    Ok(Json(json!(
        s.store.update_query(id, &query.name, query.query).await?
    )))
}

async fn delete_query(State(s): Data, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    s.store.delete_query(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn projects(State(s): Data) -> Payload {
    let mut result = Vec::new();
    let mut query = SearchQuery {
        kinds: vec!["project".into()],
        page_size: 200,
        sort: "name".into(),
        ..Default::default()
    };
    loop {
        let page = s.store.search(query.clone()).await?;
        let last_page =
            page.items.is_empty() || result.len() as u64 + page.items.len() as u64 >= page.total;
        result.extend(page.items);
        if last_page {
            break;
        }
        query.page += 1;
    }
    Ok(Json(json!(result)))
}
async fn project(State(s): Data, Path(id): Path<i64>) -> Payload {
    let asset = s.store.get(id).await?;
    if asset.kind != "project" {
        return Err(ApiError::missing());
    }
    Ok(Json(json!(asset)))
}

#[derive(Deserialize)]
struct Page {
    q: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
}
async fn package_entries(State(s): Data, Path(id): Path<i64>, Query(p): Query<Page>) -> Payload {
    Ok(Json(
        s.indexer
            .package_entries(
                id,
                p.q.as_deref().unwrap_or(""),
                p.offset.unwrap_or(0),
                p.limit.unwrap_or(100),
            )
            .await?,
    ))
}
async fn project_assets(State(s): Data, Path(id): Path<i64>, Query(p): Query<Page>) -> Payload {
    Ok(Json(
        s.indexer
            .project_assets(id, p.offset.unwrap_or(0), p.limit.unwrap_or(50))
            .await?,
    ))
}
async fn files(State(s): Data, Path(id): Path<i64>) -> Payload {
    Ok(Json(s.indexer.files(id).await?))
}
async fn relations(State(s): Data, Path(id): Path<i64>) -> Payload {
    Ok(Json(s.indexer.relations(id).await?))
}

#[derive(Deserialize)]
struct RelationInput {
    target_id: i64,
    kind: String,
}

async fn add_relation(
    State(s): Data,
    Path(id): Path<i64>,
    Json(input): Json<RelationInput>,
) -> Payload {
    Ok(Json(
        s.indexer
            .add_relation(id, input.target_id, &input.kind)
            .await?,
    ))
}

async fn remove_relation(
    State(s): Data,
    Path(id): Path<i64>,
    Json(input): Json<RelationInput>,
) -> Payload {
    Ok(Json(
        s.indexer
            .remove_relation(id, input.target_id, &input.kind)
            .await?,
    ))
}

#[derive(Deserialize)]
struct NewLocation {
    path: PathBuf,
}

async fn relink(State(s): Data, Path(id): Path<i64>, Json(input): Json<NewLocation>) -> Payload {
    Ok(Json(s.indexer.relink(id, &input.path).await?))
}

async fn roots(State(s): Data) -> Payload {
    Ok(Json(s.indexer.roots().await?))
}
async fn root(State(s): Data, Path(id): Path<String>) -> Payload {
    Ok(Json(s.indexer.root(&id).await?))
}

#[derive(Deserialize)]
struct NewRoot {
    path: String,
    name: Option<String>,
    recursive: Option<bool>,
    #[serde(default, alias = "ignores")]
    ignore_patterns: Vec<String>,
}
async fn add_root(State(s): Data, Json(root): Json<NewRoot>) -> Payload {
    Ok(Json(
        s.indexer
            .add_root(
                FsPath::new(&root.path),
                root.name.as_deref(),
                root.recursive.unwrap_or(true),
                &root.ignore_patterns,
            )
            .await?,
    ))
}
async fn edit_root(
    State(s): Data,
    Path(id): Path<String>,
    Json(mut patch): Json<Value>,
) -> Payload {
    if let Some(fields) = patch.as_object_mut() {
        if let Some(ignores) = fields.remove("ignore_patterns") {
            fields.insert("ignores".into(), ignores);
        }
    }
    Ok(Json(s.indexer.edit_root(&id, patch).await?))
}
async fn remove_root(State(s): Data, Path(id): Path<String>) -> ApiResult<StatusCode> {
    s.indexer.remove_root(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn rescan(State(s): Data, Path(id): Path<String>) -> Payload {
    Ok(Json(s.indexer.rescan(&id).await?))
}
async fn jobs(State(s): Data) -> Payload {
    Ok(Json(s.indexer.jobs().await?))
}
async fn job(State(s): Data, Path(id): Path<String>) -> Payload {
    Ok(Json(s.indexer.job(&id).await?))
}

#[derive(Deserialize)]
struct StartJob {
    #[serde(alias = "rootId")]
    root_id: String,
}
async fn start_job(State(s): Data, Json(job): Json<StartJob>) -> Payload {
    Ok(Json(s.indexer.rescan(&job.root_id).await?))
}
async fn cancel_job(State(s): Data, Path(id): Path<String>) -> ApiResult<StatusCode> {
    s.indexer.cancel_job(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ImportPath {
    license: Option<store::License>,
    path: String,
    #[serde(default)]
    tags: Vec<String>,
    collection: Option<String>,
}
async fn import_path(State(s): Data, Json(p): Json<ImportPath>) -> Payload {
    Ok(Json(
        s.indexer
            .import_licensed_path(
                FsPath::new(&p.path),
                &p.tags,
                p.collection.as_deref(),
                p.license.as_ref(),
            )
            .await?,
    ))
}

/// Keep the staged directory only when the database has accepted the upload.
struct StagedUpload(PathBuf);
impl Drop for StagedUpload {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

async fn upload(State(s): Data, Query(file): Query<Named>, mut body: Body) -> Payload {
    let filename = FsPath::new(&file.name);
    if file.name.is_empty()
        || filename.file_name() != Some(filename.as_os_str())
        || file
            .name
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
    {
        return Err(ApiError::bad("无效的文件名"));
    }
    let upload_dir = s.data_dir.join("uploads").join(Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&upload_dir).await?;
    let mut staged = StagedUpload(upload_dir);
    let path = staged.0.join(filename);
    let mut output = tokio::fs::File::create_new(&path).await?;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| ApiError::bad(e.to_string()))?;
        if let Ok(chunk) = frame.into_data() {
            output.write_all(&chunk).await?;
        }
    }
    output.flush().await?;
    drop(output);
    let result = s.indexer.import_path(&path, &[], None).await?;
    let asset = result["items"]
        .as_array()
        .and_then(|items| items.first())
        .ok_or_else(|| ApiError::bad("索引器未识别该资产"))?
        .clone();
    staged.0.clear();
    Ok(Json(asset))
}

#[derive(Deserialize)]
struct FileParams {
    path: Option<String>,
    download: Option<bool>,
}

async fn file(
    State(s): Data,
    Path(id): Path<i64>,
    Query(params): Query<FileParams>,
    req: Request,
) -> ApiResult<Response> {
    let path = s.indexer.file_path(id, params.path.as_deref()).await?;
    serve_asset_file(path, req, params.download.unwrap_or(false)).await
}
async fn content(
    State(s): Data,
    Path((id, relative)): Path<(i64, String)>,
    req: Request,
) -> ApiResult<Response> {
    let path = s.indexer.file_path(id, Some(&relative)).await?;
    serve_asset_file(path, req, false).await
}
async fn thumbnail(State(s): Data, Path(id): Path<i64>, req: Request) -> ApiResult<Response> {
    let path = s
        .indexer
        .thumbnail(&id.to_string())
        .await?
        .ok_or_else(ApiError::missing)?;
    serve_asset_file(path, req, false).await
}
async fn serve_asset_file(path: PathBuf, req: Request, download: bool) -> ApiResult<Response> {
    if !tokio::fs::metadata(&path).await?.is_file() {
        return Err(ApiError::missing());
    }
    let mut response = ServeFile::new(&path).try_call(req).await?.map(Body::new);
    // Revalidate access after a soft delete even when the file itself has not changed.
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    // Imported source documents share the app origin. Raw previews have no script privileges.
    response.headers_mut().insert(
        "content-security-policy",
        HeaderValue::from_static("sandbox"),
    );
    response.headers_mut().insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    if download {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let encoded = name
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>();
        let disposition = format!("attachment; filename*=UTF-8''{encoded}");
        response.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposition).unwrap(),
        );
    }
    Ok(response)
}
