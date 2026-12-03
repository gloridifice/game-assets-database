use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path as RoutePath, Query, State},
    http::{HeaderMap, header},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Column, Row, SqlitePool, TypeInfo, ValueRef};
use tokio::fs;
use tokio_util::io::ReaderStream;

use crate::{AppState, api::ApiError};

pub async fn init(pool: &SqlitePool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS app_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/settings", get(settings).patch(change_settings))
        .route("/api/cache/clear", post(clear_cache))
        .route("/api/backup", post(create_backup))
        .route("/api/backups", get(list_backups))
        .route("/api/backups/{name}", get(download_backup))
        .route("/api/restore", post(restore))
        .route("/api/export", get(export))
}

async fn get_settings(s: &AppState) -> Result<Value> {
    let values: Vec<(String, String)> = sqlx::query_as("SELECT key,value FROM app_settings")
        .fetch_all(&s.store.pool)
        .await?;
    let map: BTreeMap<_, _> = values.into_iter().collect();
    let cache = s.data_dir.join("thumbnails");
    Ok(json!({
        "database_path": display_path(&s.data_dir.join("catalog.sqlite3")),
        "cache_path": display_path(&cache),
        "cache_size_bytes": cache_files(&cache, false).await?,
        "cache_limit_mb": map.get("cacheLimitMb").and_then(|v| v.parse::<u32>().ok()).unwrap_or(512),
        "watch_enabled": map.get("watchEnabled").is_none_or(|v| v != "false"),
        "mcp_command": display_path(&std::env::current_exe()?),
        "mcp_args": ["mcp"],
        "mcp_env": { "GAME_DATABASE_DATA_DIR": display_path(&s.data_dir) }
    }))
}

fn display_path(path: &Path) -> String {
    let p = path.to_string_lossy();
    if cfg!(windows) {
        if let Some(unc) = p.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{}", unc);
        }
        if let Some(clean) = p.strip_prefix(r"\\?\") {
            return clean.to_owned();
        }
    }
    p.into_owned()
}

async fn settings(State(s): State<AppState>) -> Result<Json<Value>, ApiError> {
    Ok(Json(get_settings(&s).await?))
}

#[derive(Deserialize)]
struct ChangeSettings {
    watch_enabled: Option<bool>,
    cache_limit_mb: Option<u32>,
}

async fn change_settings(
    State(s): State<AppState>,
    Json(input): Json<ChangeSettings>,
) -> Result<Json<Value>, ApiError> {
    if input.cache_limit_mb == Some(0) {
        return Err(ApiError::bad("缓存容量必须大于 0 MB"));
    }
    let mut tx = s.store.pool.begin().await.map_err(anyhow::Error::from)?;
    for (key, value) in [
        ("watchEnabled", input.watch_enabled.map(|v| v.to_string())),
        ("cacheLimitMb", input.cache_limit_mb.map(|v| v.to_string())),
    ] {
        if let Some(value) = value {
            sqlx::query("INSERT INTO app_settings(key,value) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
                .bind(key).bind(value).execute(&mut *tx).await.map_err(anyhow::Error::from)?;
        }
    }
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(Json(get_settings(&s).await?))
}

async fn cache_files(dir: &Path, remove: bool) -> Result<u64> {
    let mut entries = match fs::read_dir(dir).await {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = 0;
    while let Some(entry) = entries.next_entry().await? {
        if !entry.file_type().await?.is_file() {
            continue;
        }
        let path = entry.path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("png" | "jpg" | "jpeg" | "webp")
        ) {
            continue;
        }
        match entry.metadata().await {
            Ok(meta) => bytes += meta.len(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        }
        if remove {
            if let Err(e) = fs::remove_file(path).await {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(e.into());
                }
            }
        }
    }
    Ok(bytes)
}

async fn clear_cache(State(s): State<AppState>) -> Result<Json<Value>, ApiError> {
    let bytes = cache_files(&s.data_dir.join("thumbnails"), true).await?;
    Ok(Json(json!({"removed_bytes": bytes})))
}

fn backup_dir(s: &AppState) -> PathBuf {
    s.data_dir.join("backups")
}
fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Serialize)]
struct BackupInfo {
    name: String,
    path: String,
    size: u64,
    created_at: u64,
}

async fn list_backups(State(s): State<AppState>) -> Result<Json<Vec<BackupInfo>>, ApiError> {
    let dir = backup_dir(&s);
    fs::create_dir_all(&dir)
        .await
        .with_context(|| format!("创建备份目录 {}", dir.display()))?;
    let mut entries = fs::read_dir(&dir).await?;
    let mut backups = vec![];
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sqlite3")
            || !entry.file_type().await?.is_file()
        {
            continue;
        }
        let meta = entry.metadata().await?;
        backups.push(BackupInfo {
            name: entry.file_name().to_string_lossy().into_owned(),
            size: meta.len(),
            path: display_path(&path),
            created_at: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .unwrap_or_default()
                .as_secs(),
        });
    }
    backups.sort_unstable_by_key(|b| std::cmp::Reverse(b.created_at));
    Ok(Json(backups))
}

async fn create_backup(State(s): State<AppState>) -> Result<Json<Value>, ApiError> {
    let dir = backup_dir(&s);
    fs::create_dir_all(&dir)
        .await
        .with_context(|| format!("创建备份目录 {}", dir.display()))?;
    let name = format!(
        "catalog-{}-{}.sqlite3",
        seconds(),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    let path = dir.join(&name);
    let tmp = path.with_extension("partial");
    if let Err(error) = s.store.backup(&tmp).await {
        let _ = fs::remove_file(tmp).await;
        return Err(error.into());
    }
    fs::rename(&tmp, &path)
        .await
        .with_context(|| format!("保存备份 {} -> {}", tmp.display(), path.display()))?;
    Ok(Json(json!({"name": name, "path": display_path(&path)})))
}

fn download_headers(mime: &'static str, name: &str) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, mime.parse()?);
    headers.insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{}\"", name).parse()?,
    );
    Ok(headers)
}

async fn download_backup(
    State(s): State<AppState>,
    RoutePath(name): RoutePath<String>,
) -> Result<(HeaderMap, Body), ApiError> {
    let name_path = Path::new(&name);
    if name_path.file_name().and_then(|n| n.to_str()) != Some(name.as_str())
        || name_path.extension().and_then(|s| s.to_str()) != Some("sqlite3")
    {
        return Err(ApiError::bad("无效的备份名称"));
    }
    let file = fs::File::open(backup_dir(&s).join(&name)).await?;
    Ok((
        download_headers("application/vnd.sqlite3", &name)?,
        Body::from_stream(ReaderStream::new(file)),
    ))
}

#[derive(Deserialize)]
struct Restore {
    path: PathBuf,
}

async fn restore(
    State(s): State<AppState>,
    Json(input): Json<Restore>,
) -> Result<Json<Value>, ApiError> {
    let path = input
        .path
        .canonicalize()
        .map_err(|_| ApiError::bad("找不到备份文件"))?;
    if path == s.data_dir.join("catalog.sqlite3").canonicalize()? {
        return Err(ApiError::bad("请选择独立备份文件"));
    }
    let _guard = s.indexer.pause_scanning().await?;
    s.store.restore(&path).await?;
    Ok(Json(json!({"restored": true})))
}

#[derive(Deserialize)]
struct Export {
    format: Option<String>,
}

// Keep one read snapshot for all related tables while writes continue in WAL mode.
async fn tables(pool: &SqlitePool, csv_only: bool) -> Result<BTreeMap<String, Vec<Value>>> {
    let mut tx = pool.begin().await?;
    let names: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_list WHERE type='table' AND schema='main' AND name NOT LIKE 'sqlite_%'")
        .fetch_all(&mut *tx).await?;
    let mut data = BTreeMap::new();
    for table in names {
        if csv_only && table != "assets" {
            continue;
        }
        // Metadata export is a browsable projection, not a backup. Keep related rows in
        // the same visibility snapshot and never include internal trash or purge state.
        let a = " IN (SELECT id FROM active_assets)";
        let c = " IN (SELECT id FROM active_collections)";
        let filter = match table.as_str() {
            "assets" => format!("id{a}"),
            "collections" => format!("id{c}"),
            "asset_files" | "asset_tags" | "asset_licenses" | "archive_members"
            | "model_thumbnails" => format!("asset_id{a}"),
            "collection_tags" | "collection_licenses" | "collection_covers" => {
                format!("collection_id{c}")
            }
            "collection_members" => format!("collection_id{c} AND asset_id{a}"),
            "license_sources" => {
                format!("asset_id{a} AND (collection_id IS NULL OR collection_id{c})")
            }
            "relations" => format!("source_id{a} AND target_id{a}"),
            "tags" | "tag_aliases" | "scan_roots" | "scan_jobs" | "package_sources"
            | "saved_queries" | "app_settings" => "1".into(),
            _ => continue,
        };
        let statement = format!("SELECT * FROM \"{table}\" WHERE {filter}");
        let rows = sqlx::query(sqlx::AssertSqlSafe(statement))
            .fetch_all(&mut *tx)
            .await?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let mut object = serde_json::Map::new();
            for col in row.columns() {
                let i = col.ordinal();
                let raw = row.try_get_raw(i)?;
                let value = if raw.is_null() {
                    Value::Null
                } else {
                    match raw.type_info().name() {
                        "INTEGER" | "BOOLEAN" => json!(row.try_get::<i64, _>(i)?),
                        "REAL" => json!(row.try_get::<f64, _>(i)?),
                        "BLOB" => json!(STANDARD.encode(row.try_get::<Vec<u8>, _>(i)?)),
                        _ => json!(row.try_get::<String, _>(i)?),
                    }
                };
                object.insert(col.name().to_owned(), value);
            }
            items.push(Value::Object(object));
        }
        data.insert(table, items);
    }
    tx.commit().await?;
    Ok(data)
}

fn csv_field(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

async fn export(
    State(s): State<AppState>,
    Query(query): Query<Export>,
) -> Result<(HeaderMap, Vec<u8>), ApiError> {
    match query.format.as_deref().unwrap_or("json") {
        "json" => {
            let data = tables(&s.store.pool, false).await?;
            let out = serde_json::to_vec(
                &json!({"format":"game-database","version":2,"created_at":seconds(),"tables":data}),
            )
            .context("export JSON")?;
            Ok((
                download_headers("application/json; charset=utf-8", "game-assets.json")?,
                out,
            ))
        }
        "csv" => {
            let data = tables(&s.store.pool, true).await?;
            let rows = data.get("assets").map(Vec::as_slice).unwrap_or_default();
            let default_fields = ["id", "name", "kind", "path", "rating", "favorite"];
            let columns: Vec<&str> = rows
                .first()
                .and_then(Value::as_object)
                .map(|r| r.keys().map(String::as_str).collect())
                .unwrap_or_else(|| default_fields.to_vec());
            let mut out = String::from("\u{feff}");
            out.push_str(
                &columns
                    .iter()
                    .map(|c| csv_field(c))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            out.push_str("\r\n");
            for row in rows {
                let cells: Vec<_> = columns
                    .iter()
                    .map(|key| match &row[*key] {
                        Value::Null => String::new(),
                        Value::String(s) => csv_field(s),
                        other => csv_field(&other.to_string()),
                    })
                    .collect();
                out.push_str(&cells.join(","));
                out.push_str("\r\n");
            }
            Ok((
                download_headers("text/csv; charset=utf-8", "game-assets.csv")?,
                out.into_bytes(),
            ))
        }
        _ => Err(ApiError::bad("format must be json or csv")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{indexer::Indexer, store::Store};

    #[tokio::test]
    async fn snapshots_preserve_settings_and_metadata_export() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("target")
            .join(format!("game-database-admin-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&data).await.unwrap();
        let store = Store::open(&data.join("catalog.sqlite3")).await.unwrap();
        init(&store.pool).await.unwrap();
        let state = AppState {
            indexer: Indexer::open(store.clone(), data.clone()).unwrap(),
            store,
            data_dir: data.clone(),
        };
        let changed = change_settings(
            State(state.clone()),
            Json(ChangeSettings {
                watch_enabled: Some(false),
                cache_limit_mb: Some(256),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(changed["watch_enabled"], false);
        assert_eq!(changed["cache_limit_mb"], 256);
        let cache = data.join("thumbnails");
        fs::create_dir(&cache).await.unwrap();
        fs::write(cache.join("1-123.png"), b"derived image")
            .await
            .unwrap();
        assert_eq!(
            clear_cache(State(state.clone())).await.unwrap().0["removed_bytes"],
            13
        );
        sqlx::query("INSERT INTO assets (name,kind,path,metadata) VALUES (?,?,?,?)")
            .bind("Forest, \"tree\"")
            .bind("model")
            .bind("oak.glb")
            .bind("{}")
            .execute(&state.store.pool)
            .await
            .unwrap();
        let saved = create_backup(State(state.clone())).await.unwrap().0;
        let (_, file) = download_backup(
            State(state.clone()),
            RoutePath(saved["name"].as_str().unwrap().into()),
        )
        .await
        .unwrap();
        let bytes = axum::body::to_bytes(file, 10_000_000).await.unwrap();
        assert!(bytes.starts_with(b"SQLite format 3"));
        let _ = change_settings(
            State(state.clone()),
            Json(ChangeSettings {
                watch_enabled: None,
                cache_limit_mb: Some(16),
            }),
        )
        .await
        .unwrap();
        let _ = restore(
            State(state.clone()),
            Json(Restore {
                path: PathBuf::from(saved["path"].as_str().unwrap()),
            }),
        )
        .await
        .unwrap();
        assert_eq!(get_settings(&state).await.unwrap()["cache_limit_mb"], 256);
        let (_, bytes) = export(State(state.clone()), Query(Export { format: None }))
            .await
            .unwrap();
        let export_result: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            export_result["tables"]["assets"][0]["name"],
            "Forest, \"tree\""
        );
        let (_, csv) = export(
            State(state.clone()),
            Query(Export {
                format: Some("csv".into()),
            }),
        )
        .await
        .unwrap();
        assert!(
            String::from_utf8(csv)
                .unwrap()
                .contains("\"Forest, \"\"tree\"\"\"")
        );
        state.store.pool.close().await;
        fs::remove_dir_all(&data).await.unwrap();
    }
}
