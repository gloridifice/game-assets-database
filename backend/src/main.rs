mod admin;
mod api;
mod cover;
mod imports;
mod indexer;
mod mcp;
mod model_glb;
mod query;
mod share;
mod store;

use std::{env, path::PathBuf};

use anyhow::{Context, Result, bail};
use axum::{Router, middleware};
use tower_http::services::{ServeDir, ServeFile};

use indexer::Indexer;
use store::Store;

#[derive(Clone)]
pub(crate) struct AppState {
    pub store: Store,
    pub indexer: Indexer,
    pub data_dir: PathBuf,
}

#[tokio::main]
async fn main() -> Result<()> {
    let mode = env::args().nth(1).unwrap_or_else(|| "serve".into());
    match mode.as_str() {
        "--help" | "-h" => {
            println!(
                "game-database [serve|mcp|index <directory>|model-glb-backfill <data> <progress> [--pilot|--report]]\n\nGAME_DATABASE_DATA_DIR  database and cache directory\nGAME_DATABASE_WEB_DIR   compiled React application\nGAME_DATABASE_ADDR      listen address (default: 127.0.0.1:4317)\nGAME_DATABASE_MCP_IMPORT_ROOTS  allowed directories for MCP writes (default: read-only)"
            );
            return Ok(());
        }
        "model-glb-backfill" => {
            let mut args = env::args_os().skip(2);
            let data = PathBuf::from(
                args.next()
                    .context("Provide the existing catalog data directory")?,
            );
            let progress = PathBuf::from(args.next().context("Provide a progress directory")?);
            let option = args.next();
            anyhow::ensure!(args.next().is_none(), "Too many backfill arguments");
            return model_glb::backfill(
                &data,
                &progress,
                option.as_deref().and_then(|o| o.to_str()),
            )
            .await;
        }
        "serve" | "mcp" | "index" => {}
        _ => bail!("unknown command {mode}. Use serve, mcp, or index <directory>."),
    }
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned();
    let executable = env::current_exe()?;
    let beside_exe = executable
        .parent()
        .context("missing executable directory")?;
    let app_home = if beside_exe.join("dist/index.html").is_file()
        || beside_exe.join("frontend/dist/index.html").is_file()
    {
        beside_exe.to_owned()
    } else if executable.starts_with(workspace.join("target")) {
        workspace
    } else {
        env::current_dir()?
    };
    let data_dir = env::var_os("GAME_DATABASE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| app_home.join("data"));
    tokio::fs::create_dir_all(&data_dir).await?;
    let data_dir = data_dir.canonicalize()?;
    let store = Store::open(&data_dir.join("catalog.sqlite3")).await?;
    admin::init(&store.pool).await?;
    if mode == "mcp" {
        let writes = imports::McpImports::configured(&store, &data_dir)?;
        mcp::run(&store, writes.as_ref(), &data_dir).await?;
        return Ok(());
    }
    let indexer = Indexer::open(store.clone(), data_dir.clone())?;
    if mode == "index" {
        let directory = env::args_os()
            .nth(2)
            .context("usage: game-database index <directory>")?;
        return index_directory(indexer, PathBuf::from(directory)).await;
    }
    indexer.start_watcher();
    let web_dir = env::var_os("GAME_DATABASE_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let portable = app_home.join("dist");
            if portable.join("index.html").is_file() {
                portable
            } else {
                app_home.join("frontend/dist")
            }
        });
    let static_files = ServeDir::new(&web_dir).fallback(ServeFile::new(web_dir.join("index.html")));
    let thumbnail_worker = indexer.clone();
    let model_worker = (store.pool.clone(), data_dir.clone());
    let state = AppState {
        store,
        indexer,
        data_dir,
    };
    let share_state = state.clone();
    let app = Router::new()
        .merge(api::routes())
        .merge(admin::routes())
        .merge(share::routes())
        .layer(middleware::from_fn(api::check_browser_origin))
        .fallback_service(static_files)
        .with_state(state);
    let addr = env::var("GAME_DATABASE_ADDR").unwrap_or_else(|_| "127.0.0.1:4317".into());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("cannot bind to {addr}"))?;
    share::start(share_state)?;
    eprintln!(
        "Game Database listening at http://{}",
        listener.local_addr()?
    );
    let mut host = listener.local_addr()?;
    if host.ip().is_unspecified() {
        host.set_ip(if host.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    thumbnail_worker.start_model_thumbnails(
        app_home.join("frontend/scripts/render-model.mjs"),
        web_dir.join("model-thumbnail.js"),
        format!("http://{host}"),
    );
    model_glb::spawn(model_worker.0, model_worker.1);
    axum::serve(listener, app).await?;
    Ok(())
}

async fn index_directory(indexer: Indexer, path: PathBuf) -> Result<()> {
    let root = indexer.add_root(&path, None, true, &[]).await?;
    let job_id = root["lastJobId"]
        .as_str()
        .context("index job was not scheduled")?;
    let mut previous = None;
    loop {
        let job = indexer.job(job_id).await?;
        let status = job["status"].as_str().context("index job has no status")?;
        let progress = (status.to_owned(), job["scanned"].as_u64().unwrap_or(0));
        if previous.as_ref() != Some(&progress) {
            eprintln!("{}: {status}, {} scanned", path.display(), progress.1);
            previous = Some(progress);
        }
        match status {
            "completed" | "cancelled" | "failed" => {
                println!("{}", serde_json::to_string(&job)?);
                if status != "completed" {
                    bail!("index job {status}");
                }
                return Ok(());
            }
            _ => tokio::time::sleep(std::time::Duration::from_millis(250)).await,
        }
    }
}
