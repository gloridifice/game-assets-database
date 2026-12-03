use super::Client;
use serde_json::{Value, json};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};
use std::{
    fs,
    io::{BufRead, BufReader, Cursor, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

struct Web {
    child: Child,
    address: String,
}
struct Response {
    status: u16,
    headers: String,
    body: Vec<u8>,
}
impl Web {
    fn start(data: &Path) -> Self {
        let mut web = Self {
            child: Command::new(env!("CARGO_BIN_EXE_game-database"))
                .arg("serve")
                .env("GAME_DATABASE_DATA_DIR", data)
                .env("GAME_DATABASE_ADDR", "127.0.0.1:0")
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
            address: String::new(),
        };
        let mut output = BufReader::new(web.child.stderr.take().unwrap());
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(
                output.read_line(&mut line).unwrap(),
                0,
                "Backend did not start: {line}"
            );
            if let Some(address) = line
                .trim()
                .strip_prefix("Game Database listening at http://")
            {
                web.address = address.to_owned();
                // Keep draining diagnostic output so the server isn't affected by a closed pipe.
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut output, &mut std::io::sink());
                });
                return web;
            }
        }
    }
    fn request(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> Response {
        let mut socket = TcpStream::connect(&self.address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        write!(socket,"{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",self.address,body.len()).unwrap();
        socket.write_all(body).unwrap();
        let mut response = Vec::new();
        socket.read_to_end(&mut response).unwrap();
        let header_end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let headers = String::from_utf8_lossy(&response[..header_end]).into_owned();
        let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        Response {
            status,
            headers,
            body: response.split_off(header_end + 4),
        }
    }
    fn json(&self, method: &str, path: &str, body: Value, status: u16) -> Value {
        let body = if method == "GET" {
            String::new()
        } else {
            body.to_string()
        };
        let r = self.request(
            method,
            path,
            "Content-Type: application/json\r\n",
            body.as_bytes(),
        );
        assert_eq!(
            r.status,
            status,
            "{method} {path}: {}",
            String::from_utf8_lossy(&r.body)
        );
        serde_json::from_slice(&r.body).unwrap()
    }
    fn wait(&self, id: &str, status: &str) -> Value {
        let start = Instant::now();
        let mut last = Value::Null;
        while start.elapsed() < Duration::from_secs(12) {
            last = self.json("GET", &format!("/api/share/jobs/{id}"), Value::Null, 200);
            if last["status"] == status {
                return last;
            }
            assert_ne!(last["status"], "failed", "{last}");
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("Wanted {status}, got {last}");
    }
    fn upload(&self, id: &str, offset: usize, bytes: &[u8], status: u16) -> Response {
        let r = self.request(
            "PUT",
            &format!("/api/share/jobs/{id}/upload"),
            &format!("Content-Type: application/octet-stream\r\nUpload-Offset: {offset}\r\n"),
            bytes,
        );
        assert_eq!(r.status, status, "{}", String::from_utf8_lossy(&r.body));
        r
    }
    fn stage(&self, bytes: &[u8]) -> String {
        let j = self.json(
            "POST",
            "/api/share/imports",
            json!({"filename":"share.zip","size":bytes.len()}),
            201,
        );
        let id = j["id"].as_str().unwrap();
        self.upload(id, 0, bytes, 204);
        id.to_owned()
    }
    fn export(&self) -> (String, Vec<u8>) {
        let j = self.json("POST", "/api/share/exports", json!({}), 202);
        let id = j["id"].as_str().unwrap();
        let job = self.wait(id, "succeeded");
        let path = job["result"]["download_path"].as_str().unwrap();
        let a = self.request("GET", path, "Range: bytes=0-63\r\n", &[]);
        let b = self.request("GET", path, "Range: bytes=64-\r\n", &[]);
        assert_eq!((a.status, b.status), (206, 206));
        let bytes = [a.body, b.body].concat();
        assert_eq!(bytes.len() as u64, job["size"].as_u64().unwrap());
        (id.to_owned(), bytes)
    }
}
impl Drop for Web {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn db(data: &Path) -> SqlitePool {
    sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(data.join("catalog.sqlite3"))
                .busy_timeout(Duration::from_secs(5)),
        )
        .await
        .unwrap()
}

fn repack(bytes: &[u8], change: impl FnOnce(&mut Value), omit: Option<&str>) -> Vec<u8> {
    let mut input = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut manifest: Value =
        serde_json::from_reader(input.by_name("catalog-share.json").unwrap()).unwrap();
    change(&mut manifest);
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut file = input.by_index(i).unwrap();
        let name = file.name().to_owned();
        if omit == Some(name.as_str()) {
            continue;
        }
        out.start_file(&name, SimpleFileOptions::default()).unwrap();
        if name == "catalog-share.json" {
            serde_json::to_writer(&mut out, &manifest).unwrap();
        } else {
            std::io::copy(&mut file, &mut out).unwrap();
        }
    }
    out.finish().unwrap().into_inner()
}

#[tokio::test]
async fn catalog_share_round_trip_across_web_mcp_and_process_restarts() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let receiver = tmp.path().join("receiver");
    let files = tmp.path().join("files");
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    fs::create_dir_all(files.join(".previews")).unwrap();
    fs::write(files.join("Mesh.obj"), obj).unwrap();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/Harbor");
    let cover = fs::read(samples.join("Tidal Caustics.png")).unwrap();
    fs::write(files.join(".previews/Mesh.png"), &cover).unwrap();
    let mut shader = fs::read(samples.join("Tidal Water.gdshader")).unwrap();
    // Exercise the file-parallel ZIP path as well as an original small enough
    // to be assigned to a different shard.
    shader.extend(b"\n/*");
    shader.resize(shader.len() + 4 * 1024 * 1024, b'x');
    shader.extend(b"*/\n");
    fs::write(files.join("Water.gdshader"), &shader).unwrap();
    let exporter = Web::start(&source);
    exporter.json("POST", "/api/import/path", json!({"path":files}), 200);
    let source_db = db(&source).await;
    sqlx::raw_sql(r#"
        INSERT INTO collections(id,name) VALUES (10,'Harbor'),(20,'Shared'),(30,'Empty'),(40,'Private');
        INSERT INTO collection_trash(collection_id) VALUES(40);
        INSERT INTO collection_members SELECT 10,id FROM assets WHERE format='obj';
        INSERT INTO collection_members SELECT 20,id FROM assets WHERE format='obj';
        INSERT INTO collection_members SELECT 40,id FROM assets WHERE format='obj';
        INSERT INTO collection_licenses VALUES(40,'{"type":"Proprietary","statement":"Credit: Harbor artist","permission":"commercial","purchased":true}');
        INSERT INTO license_sources SELECT id,40 FROM assets WHERE format='obj';
        INSERT INTO tags VALUES('theme:marine','','Sender'),('theme:marine/water','','Water'),('identical','','Same');
        INSERT INTO tag_aliases VALUES('sea','theme:marine'),('az','identical'),('Z','identical');
        INSERT INTO asset_tags SELECT id,'theme:marine/water','manual' FROM assets WHERE format='obj';
        INSERT INTO collection_tags VALUES(20,'identical');
        UPDATE assets SET description='Model annotation',rating=4,favorite=1,metadata=json_set(metadata,'$.source','https://example.test/asset') WHERE format='obj';
        INSERT INTO assets(name,kind) VALUES('Synthetic project','project'),('Trashed asset','other');
        INSERT INTO asset_trash(asset_id) SELECT id FROM assets WHERE name='Trashed asset';
        INSERT INTO relations SELECT p.id,a.id,'contains','manual' FROM assets p,assets a WHERE p.name='Synthetic project' AND a.format='obj';
        INSERT INTO relations SELECT p.id,a.id,'contains','manual' FROM assets p,assets a WHERE p.name='Synthetic project' AND a.name='Trashed asset';
        INSERT INTO app_settings VALUES('example-token','sensitive-sender-setting');
    "#).execute(&source_db).await.unwrap();
    for (position, name) in [(0, "Second uploaded"), (1, "First uploaded")] {
        sqlx::query("INSERT INTO collection_covers(collection_id,position,name,mime_type,image) VALUES(10,?,?, 'image/png', ?)")
            .bind(position).bind(name).bind(&cover).execute(&source_db).await.unwrap();
    }
    let (export_id, zip) = exporter.export();
    let (_, new_zip) = exporter.export();
    let mut archive = ZipArchive::new(Cursor::new(&zip)).unwrap();
    let manifest: Value =
        serde_json::from_reader(archive.by_name("catalog-share.json").unwrap()).unwrap();
    let wire = manifest.to_string();
    for excluded in [
        "Trashed asset",
        "Private",
        "sensitive-sender-setting",
        "example-token",
        "root_id",
        "scan_roots",
    ] {
        assert!(!wire.contains(excluded), "{excluded}");
    }
    assert!(wire.contains("https://example.test/asset"));
    assert!(
        archive
            .file_names()
            .any(|name| name.ends_with(".previews/Mesh.png"))
    );
    // The small model is assigned separately from the large shader. Losing it
    // must fail the whole job rather than publishing an incomplete archive.
    fs::remove_file(files.join("Mesh.obj")).unwrap();
    let failed = exporter.json("POST", "/api/share/exports", json!({}), 202);
    let failed_id = failed["id"].as_str().unwrap();
    let failed = exporter.wait(failed_id, "failed");
    assert_eq!(failed["error"]["code"], "missing_file");
    assert_eq!(
        exporter
            .request(
                "GET",
                &format!("/api/share/jobs/{failed_id}/download"),
                "",
                &[]
            )
            .status,
        409
    );
    drop(exporter);
    fs::remove_dir_all(&files).unwrap();
    fs::create_dir(&files).unwrap();

    let mut web = Web::start(&receiver);
    let receiver_db = db(&receiver).await;
    sqlx::raw_sql(r#"
        INSERT INTO collections(id,name) VALUES(30,'harbor');
        INSERT INTO collection_trash(collection_id) VALUES(30);
        INSERT INTO assets(id,name,kind,description) VALUES(150,'Mesh','model','Keep this existing asset');
        INSERT INTO tags VALUES('theme:marine','','Receiver'),('identical','','Same'),('sea','','Conflict');
        INSERT INTO tag_aliases VALUES('az','identical'),('Z','identical');
    "#).execute(&receiver_db).await.unwrap();
    let mut reader = Client::start(&receiver, None);
    assert_eq!(
        reader.call(
            "start_catalog_share_import",
            json!({"filename":"share.zip","size":zip.len()})
        )["error"]["code"],
        -32602
    );
    drop(reader);
    let mut mcp = Client::start(&receiver, Some(&files));
    let started = mcp.success(
        "start_catalog_share_import",
        json!({"filename":"share.zip","size":zip.len()}),
    );
    let id = started["id"].as_str().unwrap();
    assert_eq!(
        started["upload"]["path"],
        format!("/api/share/jobs/{id}/upload")
    );
    let split = zip.len() / 2;
    web.upload(id, 0, &zip[..split], 204);
    drop(web);
    web = Web::start(&receiver);
    let conflict = web.upload(id, 0, &zip[..split], 409);
    assert!(
        conflict
            .headers
            .contains(&format!("upload-offset: {split}"))
    );
    let observed = mcp.success("get_catalog_share_import", json!({"job_id":id}));
    assert_eq!(observed["offset"], split);
    web.upload(id, split, &zip[split..], 204);
    drop(mcp);
    let preview = web.wait(id, "awaiting_confirmation");
    assert_eq!(
        preview["preview"]["collection_renames"],
        json!([{"from":"Harbor","to":"Harbor (2)"}])
    );
    assert_eq!(
        preview["preview"]["counts"],
        json!({"collections":3,"assets":3,"tags":3,"aliases":3,"covers":2,"files":3,"memberships":2,"relationships":1})
    );
    assert!(
        preview["preview"]["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["from"] == "identical" && t["reuse"] == true)
    );
    assert!(
        preview["preview"]["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["to"] == "theme:marine (2)/water")
    );
    drop(web);
    web = Web::start(&receiver);
    assert_eq!(
        web.wait(id, "awaiting_confirmation")["preview_revision"],
        preview["preview_revision"]
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM assets")
            .fetch_one(&receiver_db)
            .await
            .unwrap(),
        1
    );
    sqlx::query("INSERT INTO collections(name) VALUES('Harbor (2)')")
        .execute(&receiver_db)
        .await
        .unwrap();
    let mut mcp = Client::start(&receiver, Some(&files));
    mcp.success(
        "confirm_catalog_share_import",
        json!({"job_id":id,"preview_revision":preview["preview_revision"]}),
    );
    let revised = web.wait(id, "awaiting_confirmation");
    assert_ne!(revised["preview_revision"], preview["preview_revision"]);
    assert_eq!(
        revised["preview"]["collection_renames"][0]["to"],
        "Harbor (3)"
    );
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(receiver.join("locks/catalog-files.lock"))
        .unwrap();
    lock.lock().unwrap();
    web.json(
        "POST",
        &format!("/api/share/jobs/{id}/confirm"),
        json!({"preview_revision":revised["preview_revision"]}),
        202,
    );
    web.wait(id, "importing");
    drop(web);
    // Reproduce the on-disk boundary left by an interrupted atomic publish: the
    // rename succeeded, but SQLite has no receipt or visible changes yet.
    let destination = receiver.join("uploads/catalog-shares").join(id);
    fs::create_dir_all(destination.parent().unwrap()).unwrap();
    fs::rename(
        receiver.join("share-work").join(id).join("stage/originals"),
        destination,
    )
    .unwrap();
    drop(lock);
    web = Web::start(&receiver);
    let result = web.wait(id, "succeeded");
    let imported: i64 =
        sqlx::query_scalar("SELECT id FROM assets WHERE description='Model annotation'")
            .fetch_one(&receiver_db)
            .await
            .unwrap();
    assert!(imported > 150);
    assert_eq!(
        web.request("GET", &format!("/api/assets/{imported}/file"), "", &[])
            .body,
        obj
    );
    assert_eq!(
        web.request("GET", &format!("/api/assets/{imported}/thumbnail"), "", &[])
            .body,
        cover
    );
    let asset = mcp.success("get_asset", json!({"asset_id":imported}));
    assert_eq!(
        (asset["favorite"].clone(), asset["rating"].clone()),
        (json!(true), json!(4))
    );
    assert_eq!(asset["tags"], json!(["theme:marine (2)/water"]));
    assert_eq!(asset["collections"], json!(["Harbor (3)", "Shared"]));
    assert_eq!(asset["license"]["statement"], "Credit: Harbor artist");
    assert_eq!(asset["license"]["purchased"], false);
    let shader_id: i64 = sqlx::query_scalar("SELECT id FROM assets WHERE format='gdshader'")
        .fetch_one(&receiver_db)
        .await
        .unwrap();
    assert!(
        web.request("GET", &format!("/api/assets/{shader_id}/file"), "", &[])
            .body
            == shader,
        "The imported shader differs from its original"
    );
    let collection_id = result["result"]["collection_ids"][0].as_i64().unwrap();
    let detail = web.json(
        "GET",
        &format!("/api/collections/{collection_id}"),
        Value::Null,
        200,
    );
    assert_eq!(detail["covers"][0]["name"], "Second uploaded");
    assert_eq!(detail["covers"][1]["name"], "First uploaded");
    let relations = web.json(
        "GET",
        &format!("/api/assets/{imported}/relations"),
        Value::Null,
        200,
    );
    assert_eq!(relations.as_array().unwrap().len(), 1);
    assert_eq!(relations[0]["asset_kind"], "project");
    assert_eq!(relations[0]["kind"], "contains");
    drop(web);
    web = Web::start(&receiver);
    assert_eq!(web.wait(id, "succeeded")["result"], result["result"]);
    let duplicate = web.stage(&zip);
    assert_eq!(
        web.wait(&duplicate, "already_imported")["result"],
        result["result"]
    );
    let next = web.stage(&new_zip);
    let pending = web.wait(&next, "awaiting_confirmation");
    web.json(
        "POST",
        &format!("/api/share/jobs/{next}/confirm"),
        json!({"preview_revision":pending["preview_revision"]}),
        202,
    );
    web.wait(&next, "succeeded");
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM assets WHERE description='Model annotation'"
        )
        .fetch_one(&receiver_db)
        .await
        .unwrap(),
        2
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT description FROM assets WHERE id=150")
            .fetch_one(&receiver_db)
            .await
            .unwrap(),
        "Keep this existing asset"
    );

    // Expiration is tested with a persisted past deadline, without sleeping 24 hours.
    let expired = web.json(
        "POST",
        "/api/share/imports",
        json!({"filename":"expired.zip","size":4}),
        201,
    );
    let expired_id = expired["id"].as_str().unwrap();
    web.upload(expired_id, 0, b"AB", 204);
    sqlx::query("UPDATE share_jobs SET expires_at=1 WHERE id=?")
        .bind(expired_id)
        .execute(&receiver_db)
        .await
        .unwrap();
    drop(web);
    let web = Web::start(&receiver);
    web.wait(expired_id, "expired");
    let scratch = receiver.join("share-work").join(expired_id);
    let deadline = Instant::now() + Duration::from_secs(3);
    while scratch.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!scratch.exists());
    assert_eq!(
        web.request("GET", &format!("/api/assets/{imported}/file"), "", &[])
            .body,
        obj
    );
    let source_db = db(&source).await;
    sqlx::query("UPDATE share_jobs SET expires_at=1 WHERE id=?")
        .bind(&export_id)
        .execute(&source_db)
        .await
        .unwrap();
    let exporter = Web::start(&source);
    assert_eq!(
        exporter
            .request(
                "GET",
                &format!("/api/share/jobs/{export_id}/download"),
                "",
                &[]
            )
            .status,
        410
    );
    exporter.wait(&export_id, "expired");
}

#[tokio::test]
async fn catalog_share_rejects_bad_packages_and_rolls_back_after_publishing() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("catalog");
    let dir = tmp.path().join("files");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("A.gdshader"), "shader_type spatial;").unwrap();
    let web = Web::start(&data);
    web.json("POST", "/api/import/path", json!({"path":dir}), 200);
    let (export_id, zip) = web.export();
    let pool = db(&data).await;
    drop(web);
    // Restarts at these two checkpoints may redo the stage, but must keep
    // the original task ID and package identity.
    sqlx::query("UPDATE share_jobs SET status='exporting',expires_at=NULL WHERE id=?")
        .bind(&export_id)
        .execute(&pool)
        .await
        .unwrap();
    let web = Web::start(&data);
    let export = web.wait(&export_id, "succeeded");
    let path = export["result"]["download_path"].as_str().unwrap();
    let rebuilt = web.request("GET", path, "", &[]);
    let mut rebuilt = ZipArchive::new(Cursor::new(rebuilt.body)).unwrap();
    let rebuilt: Value =
        serde_json::from_reader(rebuilt.by_name("catalog-share.json").unwrap()).unwrap();
    assert_eq!(rebuilt["package_id"], export_id);
    let incomplete = repack(&zip, |_| {}, Some("files/1/A.gdshader"));
    for (bytes, expected) in [
        (&b"not a ZIP"[..], "invalid_zip"),
        (
            &repack(&zip, |m| m["version"] = json!(2), None),
            "unsupported_version",
        ),
        (&incomplete, "missing_file"),
        (
            &repack(&zip, |m| m["memberships"] = json!([[999, 999]]), None),
            "invalid_zip",
        ),
    ] {
        let id = web.stage(bytes);
        assert_eq!(web.wait(&id, "failed")["error"]["code"], expected);
    }
    let id = web.stage(&zip);
    web.wait(&id, "awaiting_confirmation");
    drop(web);
    sqlx::query("UPDATE share_jobs SET status='validating',preview=NULL,preview_revision=NULL,expires_at=NULL WHERE id=?").bind(&id).execute(&pool).await.unwrap();
    let web = Web::start(&data);
    let preview = web.wait(&id, "awaiting_confirmation");
    sqlx::query("CREATE TRIGGER reject_share BEFORE INSERT ON share_receipts BEGIN SELECT RAISE(ABORT,'forced write failure'); END").execute(&pool).await.unwrap();
    web.json(
        "POST",
        &format!("/api/share/jobs/{id}/confirm"),
        json!({"preview_revision":preview["preview_revision"]}),
        202,
    );
    let failure = web.wait(&id, "failed");
    assert!(
        failure["error"]["message"]
            .as_str()
            .unwrap()
            .contains("forced write failure")
    );
    assert!(!data.join("uploads/catalog-shares").join(&id).exists());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM assets")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM scan_roots")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    sqlx::query("DROP TRIGGER reject_share")
        .execute(&pool)
        .await
        .unwrap();
    let retry = web.stage(&zip);
    let pending = web.wait(&retry, "awaiting_confirmation");
    sqlx::query("UPDATE share_jobs SET expires_at=1 WHERE id=?")
        .bind(&retry)
        .execute(&pool)
        .await
        .unwrap();
    drop(web);
    let web = Web::start(&data);
    web.wait(&retry, "expired");
    web.json(
        "POST",
        &format!("/api/share/jobs/{retry}/confirm"),
        json!({"preview_revision":pending["preview_revision"]}),
        410,
    );
    assert!(!data.join("uploads/catalog-shares").join(retry).exists());
    fs::remove_file(dir.join("A.gdshader")).unwrap();
    let export = web.json("POST", "/api/share/exports", json!({}), 202);
    let missing = web.wait(export["id"].as_str().unwrap(), "failed");
    assert_eq!(missing["error"]["code"], "missing_file");
}
