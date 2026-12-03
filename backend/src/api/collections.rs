use super::*;
use crate::cover::{Cover, MAX_BYTES};
use crate::store::CollectionFilter;
use axum::{body::Bytes, extract::DefaultBodyLimit, routing::put};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/collections", get(list).post(create))
        .route(
            "/api/collections/{id}",
            get(detail).put(update).delete(remove),
        )
        .route("/api/collections/{id}/members/{asset_id}", put(add_member))
        .route(
            "/api/collections/{id}/covers",
            post(upload_cover).layer(DefaultBodyLimit::max(MAX_BYTES)),
        )
        .route("/api/collections/{id}/covers/from-asset", post(from_asset))
        .route("/api/collections/{id}/covers/order", put(order))
        .route(
            "/api/collections/{id}/covers/{cover_id}",
            get(image).delete(delete_cover),
        )
}

async fn list(State(s): Data, Query(filter): Query<CollectionFilter>) -> Payload {
    Ok(Json(json!(s.store.collections(&filter).await?)))
}

async fn detail(State(s): Data, Path(id): Path<i64>) -> Payload {
    Ok(Json(json!(s.store.collection(id).await?)))
}

#[derive(Deserialize)]
struct Input {
    name: String,
    license: Option<store::License>,
    #[serde(default)]
    tags: Vec<String>,
}
async fn create(State(s): Data, Json(input): Json<Input>) -> Payload {
    Ok(Json(json!(
        s.store
            .save_collection(None, &input.name, &input.tags, input.license.as_ref())
            .await?
    )))
}
async fn update(State(s): Data, Path(id): Path<i64>, Json(input): Json<Input>) -> Payload {
    Ok(Json(json!(
        s.store
            .save_collection(Some(id), &input.name, &input.tags, input.license.as_ref())
            .await?
    )))
}
async fn remove(State(s): Data, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    s.store.delete_collection(id).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn add_member(
    State(s): Data,
    Path((id, asset_id)): Path<(i64, i64)>,
) -> ApiResult<StatusCode> {
    s.store.add_member(id, asset_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn upload_cover(
    State(s): Data,
    Path(id): Path<i64>,
    Query(file): Query<Named>,
    bytes: Bytes,
) -> Payload {
    let cover = tokio::task::spawn_blocking(move || Cover::decode(file.name, bytes.to_vec()))
        .await
        .map_err(anyhow::Error::from)??;
    save_image(&s, id, cover).await
}

#[derive(Deserialize)]
struct AssetSource {
    asset_id: i64,
}
async fn from_asset(
    State(s): Data,
    Path(id): Path<i64>,
    Json(input): Json<AssetSource>,
) -> Payload {
    // Resolve a registered file through the indexer's normal root/missing-file checks, not a supplied path or URL.
    let path = s.indexer.file_path(input.asset_id, None).await?;
    let cover = tokio::task::spawn_blocking(move || {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("封面")
            .to_owned();
        Cover::read(name, std::fs::File::open(path)?)
    })
    .await
    .map_err(anyhow::Error::from)??;
    save_image(&s, id, cover).await
}

async fn save_image(s: &AppState, id: i64, cover: Cover) -> Payload {
    Ok(Json(
        json!({"id": s.store.add_cover(id, &cover.name, cover.mime, cover.bytes).await?}),
    ))
}

async fn image(State(s): Data, Path((id, cover_id)): Path<(i64, i64)>) -> ApiResult<Response> {
    let (mime, bytes) = s.store.cover_image(id, cover_id).await?;
    Ok((
        [
            (header::CONTENT_TYPE, mime.as_str()),
            (header::CACHE_CONTROL, "no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "sandbox"),
        ],
        bytes,
    )
        .into_response())
}
async fn delete_cover(
    State(s): Data,
    Path((id, cover_id)): Path<(i64, i64)>,
) -> ApiResult<StatusCode> {
    s.store.remove_cover(id, cover_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
struct Order {
    cover_ids: Vec<i64>,
}
async fn order(
    State(s): Data,
    Path(id): Path<i64>,
    Json(order): Json<Order>,
) -> ApiResult<StatusCode> {
    s.store.order_covers(id, &order.cover_ids).await?;
    Ok(StatusCode::NO_CONTENT)
}
