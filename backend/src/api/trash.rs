use super::*;
use crate::store::TrashSelection;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/trash", get(list))
        .route("/api/trash/move", post(move_items))
        .route("/api/trash/restore", post(restore))
        .route("/api/trash/purge/preview", post(preview))
        .route("/api/trash/purge", post(purge))
}

async fn list(State(s): Data) -> Payload {
    Ok(Json(
        json!({"items":s.store.trash().await?,"pending":s.indexer.pending_purge().await?}),
    ))
}

async fn move_items(
    State(s): Data,
    Json(selection): Json<TrashSelection>,
) -> ApiResult<StatusCode> {
    s.store.move_to_trash(selection).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn restore(State(s): Data, Json(selection): Json<TrashSelection>) -> ApiResult<StatusCode> {
    s.store.restore_trash(selection).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn preview(State(s): Data, Json(selection): Json<TrashSelection>) -> Payload {
    Ok(Json(json!(s.indexer.preview_purge(selection).await?)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Purge {
    selection: TrashSelection,
    token: String,
    #[serde(default)]
    include_indexed_originals: bool,
}

async fn purge(State(s): Data, Json(input): Json<Purge>) -> ApiResult<StatusCode> {
    s.indexer
        .confirm_purge(
            input.selection,
            input.token,
            input.include_indexed_originals,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
