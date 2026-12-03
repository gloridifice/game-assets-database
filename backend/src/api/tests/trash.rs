use super::*;
use std::{fs, path::Path};

impl Fixture {
    async fn status(&self, method: Method, route: &str, body: Value) -> StatusCode {
        self.bytes(
            Request::builder()
                .method(method)
                .uri(format!("/api/{route}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .0
    }

    async fn preview(&self, selection: &Value) -> Value {
        self.json(Method::POST, "trash/purge/preview", selection.clone())
            .await
    }

    async fn confirm(&self, selection: &Value, plan: &Value, indexed: Option<bool>) -> StatusCode {
        let mut body = json!({"selection":selection,"token":plan["token"]});
        if let Some(opt_in) = indexed {
            body["include_indexed_originals"] = json!(opt_in);
        }
        self.status(Method::POST, "trash/purge", body).await
    }
}

#[tokio::test]
async fn ordinary_delete_hides_records_and_collection_purge_preserves_survivor_license() {
    let f = Fixture::new().await;
    let imported = f.json(Method::POST,"import/package/path", {
        let folder=f.tmp.path().join("buoys");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("buoy.obj"), b"v 1 2 3").unwrap();
        fs::write(folder.join("meta.import.json"), json!({"name":"Buoys","license":{"type":"CC-BY-4.0","statement":"Keep me"},"assets":[{"path":"buoy.obj"}]}).to_string()).unwrap();
        json!({"path":folder})
    }).await;
    let cid = &imported["collection_id"];
    let asset = f
        .json(Method::POST, "search", json!({"collection_id":cid}))
        .await["items"][0]
        .clone();
    let id = &asset["id"];
    let original = Path::new(asset["path"].as_str().unwrap());
    let (status, body) = f
        .bytes(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/collections/{cid}/covers?name=cover.png"))
                .body(Body::from(
                    include_bytes!("../../../../examples/Harbor/Tidal Caustics.png").to_vec(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let cover = serde_json::from_slice::<Value>(&body).unwrap()["id"].clone();
    let assets = json!({"assets":[id]});
    let collections = json!({"collections":[cid]});
    assert_eq!(
        f.status(Method::POST, "trash/purge/preview", assets.clone())
            .await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.status(Method::DELETE, &format!("assets/{id}"), Value::Null)
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.status(Method::DELETE, &format!("assets/{id}"), Value::Null)
            .await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.json(Method::GET, &format!("collections/{cid}"), Value::Null)
            .await["count"],
        0
    );
    for suffix in [
        "",
        "/files",
        "/relations",
        "/file",
        "/thumbnail",
        "/package",
        "/download",
    ] {
        assert_eq!(
            f.status(Method::GET, &format!("assets/{id}{suffix}"), Value::Null)
                .await,
            StatusCode::NOT_FOUND,
            "{suffix}"
        );
    }
    let export = f.json(Method::GET, "export", Value::Null).await;
    assert_eq!(export["tables"]["assets"], json!([]));
    assert!(export["tables"].get("asset_trash").is_none());
    assert_eq!(
        f.status(Method::DELETE, &format!("collections/{cid}"), Value::Null)
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.status(
            Method::GET,
            &format!("collections/{cid}/covers/{cover}"),
            Value::Null
        )
        .await,
        StatusCode::NOT_FOUND
    );
    let plan = f.preview(&collections).await;
    assert_eq!(plan["cover_count"], 1);
    assert_eq!(plan["files"], json!([]));
    assert_eq!(
        f.confirm(&collections, &plan, None).await,
        StatusCode::NO_CONTENT
    );
    assert!(original.is_file());
    f.json(Method::POST, "trash/restore", assets).await;
    let restored = f
        .json(Method::GET, &format!("assets/{id}"), Value::Null)
        .await;
    assert_eq!(restored["license"], asset["license"]);
    assert_eq!(restored["license_source"], Value::Null);
    assert_eq!(
        f.status(Method::POST, "trash/restore", collections).await,
        StatusCode::NOT_FOUND
    );
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn purge_removes_managed_but_only_opted_in_exclusive_originals() {
    let f = Fixture::new().await;
    let (status, bytes) = f
        .bytes(
            Request::builder()
                .method(Method::POST)
                .uri("/api/import/file?name=upload.png")
                .body(Body::from(
                    include_bytes!("../../../../examples/Harbor/Tidal Caustics.png").to_vec(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let uploaded: Value = serde_json::from_slice(&bytes).unwrap();
    let upload_id = &uploaded["id"];
    let upload_path = Path::new(uploaded["path"].as_str().unwrap());
    assert_eq!(
        f.status(
            Method::GET,
            &format!("assets/{upload_id}/thumbnail"),
            Value::Null
        )
        .await,
        StatusCode::OK
    );
    let root = f.tmp.path().join("originals");
    fs::create_dir(&root).unwrap();
    for file in ["keep.obj", "delete.obj", "shared.bin"] {
        fs::write(root.join(file), format!("source {file}")).unwrap();
    }
    fs::write(
        root.join("consumer.gltf"),
        r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"shared.bin","byteLength":17}]}"#,
    )
    .unwrap();
    let indexed = f
        .json(Method::POST, "import/path", json!({"path":root}))
        .await;
    let asset = |name| {
        indexed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == name)
            .unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let (keep, remove, shared, consumer) = (
        asset("keep"),
        asset("delete"),
        asset("shared"),
        asset("consumer"),
    );
    // A DB-registered managed derivative is owned; a matching filename alone is not.
    let data = f.tmp.path().join("data");
    let model_cache = data.join(crate::model_glb::DIR);
    fs::create_dir(&model_cache).unwrap();
    let key = format!("{keep}-{}.glb", uuid::Uuid::new_v4().simple());
    let unregistered = model_cache.join(format!("{keep}-{}.glb", uuid::Uuid::new_v4().simple()));
    let artifact = model_cache.join(&key);
    let bytes = include_bytes!("../../../../examples/Harbor/Channel Buoy.glb");
    fs::write(&artifact, bytes).unwrap();
    fs::write(&unregistered, bytes).unwrap();
    let db = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(data.join("catalog.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE model_glb_derivatives SET state='ready',file_key=?,checksum=?,size_bytes=? WHERE asset_id=?")
        .bind(key).bind(blake3::hash(bytes).to_hex().to_string()).bind(bytes.len() as i64).bind(keep).execute(&db).await.unwrap();
    db.close().await;
    let first = json!({"assets":[upload_id,keep]});
    f.json(Method::POST, "trash/move", first.clone()).await;
    // Same path import must not resurrect a trashed record.
    assert_eq!(
        f.json(
            Method::POST,
            "import/path",
            json!({"path":root.join("keep.obj")})
        )
        .await["total"],
        0
    );
    let plan = f.preview(&first).await;
    let files = plan["files"].as_array().unwrap();
    assert_eq!(
        files.iter().filter(|x| x["action"] == "managed").count(),
        3,
        "{plan}"
    );
    assert!(files.iter().any(|x| x["action"] == "indexed"));
    assert_eq!(f.confirm(&first, &plan, None).await, StatusCode::NO_CONTENT);
    assert!(!upload_path.exists());
    assert!(!artifact.exists());
    assert!(unregistered.is_file());
    assert!(root.join("keep.obj").is_file());
    for file in files.iter().filter(|x| x["action"] == "managed") {
        assert!(!Path::new(file["path"].as_str().unwrap()).exists());
    }
    let root_id = indexed["rootId"].as_str().unwrap();
    let job = f
        .json(
            Method::POST,
            &format!("roots/{root_id}/rescan"),
            Value::Null,
        )
        .await;
    let job_id = job["id"].as_str().unwrap();
    for _ in 0..100 {
        let state = f
            .json(Method::GET, &format!("jobs/{job_id}"), Value::Null)
            .await;
        if state["status"] == "completed" {
            break;
        }
        assert!(state["status"] != "failed", "{state}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        f.json(Method::GET, &format!("jobs/{job_id}"), Value::Null)
            .await["status"],
        "completed"
    );
    assert_eq!(
        f.json(Method::POST, "search", json!({"q":"keep"})).await["total"],
        0
    );
    let reimport = f
        .json(
            Method::POST,
            "import/path",
            json!({"path":root.join("keep.obj")}),
        )
        .await;
    assert_eq!(reimport["total"], 1);
    assert_ne!(reimport["items"][0]["id"], keep);
    let next = json!({"assets":[remove,shared]});
    f.json(
        Method::POST,
        "trash/move",
        json!({"assets":[consumer,remove,shared]}),
    )
    .await;
    let plan = f.preview(&next).await;
    assert!(
        plan["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["action"] == "protected"
                && x["path"].as_str().unwrap().ends_with("shared.bin")),
        "{plan}"
    );
    assert_eq!(
        f.confirm(&next, &plan, Some(true)).await,
        StatusCode::NO_CONTENT
    );
    assert!(!root.join("delete.obj").exists());
    assert!(root.join("shared.bin").is_file());
    f.json(Method::POST, "trash/restore", json!({"assets":[consumer]}))
        .await;
    assert_eq!(
        f.status(
            Method::GET,
            &format!("assets/{consumer}/content/shared.bin"),
            Value::Null
        )
        .await,
        StatusCode::OK
    );
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn purge_does_not_unlink_a_hard_link_or_a_disguised_database_backup() {
    let f = Fixture::new().await;
    let root = f.tmp.path().join("sources");
    fs::create_dir(&root).unwrap();
    let original = root.join("model.obj");
    let alias = f.tmp.path().join("model-copy.obj");
    fs::write(&original, b"v 1 2 3").unwrap();
    fs::hard_link(&original, &alias).unwrap();
    let backup = f.json(Method::POST, "backup", Value::Null).await;
    let disguised = root.join("backup.obj");
    fs::copy(backup["path"].as_str().unwrap(), &disguised).unwrap();
    let imported = f
        .json(Method::POST, "import/path", json!({"path":root}))
        .await;
    assert_eq!(imported["total"], 2);
    let selection = json!({"assets":imported["items"].as_array().unwrap().iter().map(|a| a["id"].clone()).collect::<Vec<_>>()});
    f.json(Method::POST, "trash/move", selection.clone()).await;
    let plan = f.preview(&selection).await;
    let files = plan["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert!(
        files.iter().all(|file| file["action"] == "protected"),
        "{plan}"
    );
    assert_eq!(
        f.confirm(&selection, &plan, Some(true)).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(fs::read(&original).unwrap(), fs::read(&alias).unwrap());
    assert!(
        fs::read(&disguised)
            .unwrap()
            .starts_with(b"SQLite format 3\0")
    );
}

#[cfg(windows)]
#[tokio::test]
async fn purge_rejects_stale_preview_and_journals_partial_failure_for_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new().await;
    let original = f.tmp.path().join("locked.obj");
    fs::write(&original, b"v 1 2 3").unwrap();
    let item = f
        .json(Method::POST, "import/path", json!({"path":original}))
        .await["items"][0]
        .clone();
    let selection = json!({"assets":[item["id"]]});
    f.json(Method::POST, "trash/move", selection.clone()).await;
    let preview = f.preview(&selection).await;
    fs::rename(&original, original.with_extension("old")).unwrap();
    fs::write(&original, b"v 1 2 3").unwrap(); // same bytes, different identity
    assert_eq!(
        f.confirm(&selection, &preview, Some(true)).await,
        StatusCode::CONFLICT
    );
    assert!(original.is_file());
    assert_eq!(
        f.status(
            Method::POST,
            "trash/purge/preview",
            json!({"assets":[item["id"]],"paths":[original]})
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let fresh = f.preview(&selection).await;
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(7)
        .open(&original)
        .unwrap();
    let status = f.confirm(&selection, &fresh, Some(true)).await;
    assert!(!status.is_success(), "{status}");
    assert_eq!(
        f.json(Method::GET, "trash", Value::Null).await["pending"],
        Value::Null
    );
    drop(held);
    // Windows refuses the disposition of a read-only file, after the first path was unlinked.
    let second = f.tmp.path().join("z-readonly.obj");
    fs::write(&second, b"v 3 2 1").unwrap();
    let other = f
        .json(Method::POST, "import/path", json!({"path":second}))
        .await["items"][0]["id"]
        .clone();
    f.json(Method::POST, "trash/move", json!({"assets":[other]}))
        .await;
    let batch = json!({"assets":[item["id"],other]});
    let mut permission = fs::metadata(&second).unwrap().permissions();
    permission.set_readonly(true);
    fs::set_permissions(&second, permission.clone()).unwrap();
    let plan = f.preview(&batch).await;
    let status = f.confirm(&batch, &plan, Some(true)).await;
    // Clear the attribute even on assertion failure so the fixture can be removed.
    permission.set_readonly(false);
    fs::set_permissions(&second, permission).unwrap();
    assert!(!status.is_success(), "{status}");
    assert!(!original.exists());
    assert_eq!(
        f.json(Method::GET, "trash", Value::Null).await["pending"]["selection"]["assets"],
        batch["assets"]
    );
    assert_eq!(
        f.status(Method::POST, "trash/restore", selection).await,
        StatusCode::CONFLICT
    );
    let retry = f.preview(&batch).await;
    assert_eq!(retry["files"][0]["action"], "missing");
    assert_eq!(
        f.confirm(&batch, &retry, Some(false)).await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        f.confirm(&batch, &retry, Some(true)).await,
        StatusCode::NO_CONTENT
    );
    assert!(!second.exists());
    assert_eq!(
        f.json(Method::GET, "trash", Value::Null).await["pending"],
        Value::Null
    );
}
