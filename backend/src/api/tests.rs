use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Request,
    http::{Method, StatusCode, header},
};
use serde_json::{Value, json};
mod trash;

use tempfile::TempDir;
use tower::ServiceExt;

use crate::{AppState, admin, indexer::Indexer, store::Store};

struct Fixture {
    router: Router,
    tmp: TempDir,
}

impl Fixture {
    async fn new() -> Self {
        let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target");
        std::fs::create_dir_all(&target).unwrap();
        let tmp = tempfile::tempdir_in(target).unwrap();
        let data_dir = tmp.path().join("data");
        std::fs::create_dir(&data_dir).unwrap();
        let store = Store::open(&data_dir.join("catalog.sqlite3"))
            .await
            .unwrap();
        admin::init(&store.pool).await.unwrap();
        let indexer = Indexer::open(store.clone(), data_dir.clone()).unwrap();
        let router = super::routes().merge(admin::routes()).with_state(AppState {
            store,
            indexer,
            data_dir,
        });
        Self { router, tmp }
    }

    async fn bytes(&self, request: Request) -> (StatusCode, Vec<u8>) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), 10 * 1024 * 1024)
            .await
            .unwrap();
        (status, body.to_vec())
    }

    async fn json(&self, method: Method, path: &str, value: Value) -> Value {
        let request = Request::builder()
            .method(method)
            .uri(format!("/api/{path}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string()))
            .unwrap();
        let (status, body) = self.bytes(request).await;
        assert!(
            status.is_success(),
            "{path}: {status} {}",
            String::from_utf8_lossy(&body)
        );
        if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        }
    }
}

fn zip_upload(manifest: &Value, cover: &[u8]) -> Request {
    use std::io::{Cursor, Write};
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in [
        ("meta.import.json", manifest.to_string().as_bytes()),
        ("models/buoy.obj", b"v 1 2 3".as_slice()),
        ("covers/art.png", cover),
        ("notes.txt", b"not an asset"),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    Request::builder()
        .method(Method::POST)
        .uri("/api/import/package")
        .header(header::CONTENT_TYPE, "application/zip")
        .body(Body::from(bytes))
        .unwrap()
}

#[tokio::test]
async fn uploaded_manifest_selects_files_and_retry_preserves_curation() {
    let f = Fixture::new().await;
    let png = include_bytes!("../../../examples/Harbor/Tidal Caustics.png");
    let mut manifest = json!({"version":1,"name":"Buoys","collection_tags":["coast"],"covers":["covers/art.png"],"assets":[{"path":"models/buoy.obj","tags":["navigation"]}]});
    let (code, body) = f.bytes(zip_upload(&manifest, png)).await;
    assert_eq!(code, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let first: Value = serde_json::from_slice(&body).unwrap();
    let cid = &first["collection_id"];
    let cover = &first["collection"]["primary_cover_id"];
    let assets = f.json(Method::POST, "search", json!({})).await;
    assert_eq!(assets["total"], 1);
    let asset = &assets["items"][0];
    let id = &asset["id"];
    assert_eq!(asset["tags"], json!(["navigation"]));
    assert_eq!(
        f.bytes(
            Request::builder()
                .uri(format!("/api/assets/{id}/file"))
                .body(Body::empty())
                .unwrap()
        )
        .await
        .1,
        b"v 1 2 3"
    );
    assert_eq!(
        f.bytes(
            Request::builder()
                .uri(format!("/api/collections/{cid}/covers/{cover}"))
                .body(Body::empty())
                .unwrap()
        )
        .await
        .1,
        png
    );
    f.json(
        Method::PATCH,
        &format!("assets/{id}"),
        json!({"rating":5,"favorite":true}),
    )
    .await;
    manifest["collection_tags"] = json!(["public"]);
    let (code, body) = f.bytes(zip_upload(&manifest, png)).await;
    assert_eq!(code, StatusCode::OK);
    let second: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(second["collection_id"], *cid);
    assert_eq!(second["collection"]["primary_cover_id"], *cover);
    assert_eq!(second["collection"]["cover_count"], 1);
    assert_eq!(second["collection"]["tags"], json!(["coast", "public"]));
    let members = f
        .json(Method::POST, "search", json!({"collection_id":cid}))
        .await;
    assert_eq!(members["total"], 1);
    assert_eq!(members["items"][0]["id"], *id);
    assert_eq!(members["items"][0]["rating"], 5);
    assert_eq!(members["items"][0]["favorite"], true);
}

#[tokio::test]
async fn manifest_members_share_a_rescannable_source_without_indexing_siblings() {
    let f = Fixture::new().await;
    let folder = f.tmp.path().join("Factory");
    std::fs::create_dir_all(folder.join("Tiles")).unwrap();
    for file in ["tile.obj", "Tiles/tile.obj"] {
        std::fs::write(folder.join(file), "v 0 0 0").unwrap();
    }
    std::fs::write(folder.join("meta.import.json"), json!({"name":"Tiny Factory","assets":[{"path":"Tiles/tile.obj","tags":["nested"]},{"path":"tile.obj"}]}).to_string()).unwrap();
    f.json(Method::POST, "import/package/path", json!({"path":folder}))
        .await;
    let roots = f.json(Method::GET, "roots", Value::Null).await;
    assert_eq!(roots.as_array().unwrap().len(), 1, "{roots}");
    let root = &roots[0];
    assert_eq!(root["name"], "Tiny Factory");
    assert_eq!(root["assetCount"], 2);
    std::fs::write(folder.join("unlisted.obj"), "draft").unwrap();
    std::fs::write(folder.join("Tiles/tile.obj"), "updated contents").unwrap();
    let job = f
        .json(
            Method::POST,
            &format!("roots/{}/rescan", root["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let j = f
                .json(
                    Method::GET,
                    &format!("jobs/{}", job["id"].as_str().unwrap()),
                    Value::Null,
                )
                .await;
            if j["status"] == "completed" {
                assert_eq!(j["updated"], 1);
                break;
            }
            assert_ne!(j["status"], "failed", "{j}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let result = f
        .json(Method::POST, "search", json!({"root_id":root["id"]}))
        .await;
    assert_eq!(result["total"], 2);
    assert!(
        result["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["tags"] == json!(["nested"]) && a["size_bytes"] == 16)
    );
}

#[tokio::test]
async fn invalid_package_never_falls_back_to_indexing_the_archive() {
    let f = Fixture::new().await;
    for m in [
        json!({"name":"bad path","assets":[{"path":"../notes.txt"}]}),
        json!({"name":"missing member","assets":[{"path":"models/buoy.obj"},{"path":"missing.txt"}]}),
        json!({"name":"bad cover","assets":[{"path":"models/buoy.obj"}],"covers":["covers/art.png"]}),
    ] {
        let (code, _) = f.bytes(zip_upload(&m, b"not a PNG")).await;
        assert!(code.is_client_error(), "{code}: {m}");
    }
    assert_eq!(f.json(Method::POST, "search", json!({})).await["total"], 0);
    assert_eq!(
        f.json(Method::GET, "collections", Value::Null).await,
        json!([])
    );
}

#[tokio::test]
async fn scan_serves_registered_gltf_dependencies_and_project_members() {
    let fixture = Fixture::new().await;
    let root = fixture.tmp.path().join("project");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("project.godot"),
        "[application]\nconfig/name=\"Ocean Lab\"\n",
    )
    .unwrap();
    std::fs::write(root.join("cube.bin"), b"abcdefghijkl").unwrap();
    std::fs::write(
        root.join("cube.gltf"),
        json!({"asset":{"version":"2.0"},"buffers":[{"uri":"cube.bin","byteLength":12}]})
            .to_string(),
    )
    .unwrap();
    image::RgbImage::new(2, 2)
        .save(root.join("wood.png"))
        .unwrap();
    let added = fixture
        .json(
            Method::POST,
            "roots",
            json!({"path":root,"name":"Ocean Lab"}),
        )
        .await;
    let job = format!("jobs/{}", added["lastJobId"].as_str().unwrap());
    let completed = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let current = fixture.json(Method::GET, &job, Value::Null).await;
            match current["status"].as_str().unwrap() {
                "completed" => break current,
                "failed" | "cancelled" => panic!("{current}"),
                _ => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        }
    })
    .await
    .unwrap();
    assert!(
        completed["errors"].as_array().unwrap().is_empty(),
        "{completed}"
    );
    let result = fixture
        .json(
            Method::POST,
            "assets/search",
            json!({"root_id":added["id"]}),
        )
        .await;
    let assets = result["items"].as_array().unwrap();
    let id = |kind: &str| {
        assets.iter().find(|a| a["kind"] == kind).unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let model = id("model");
    let projects = fixture.json(Method::GET, "projects", Value::Null).await;
    assert!(
        projects[0]["metadata"]["asset_count"].as_i64().unwrap() >= 2,
        "{projects}"
    );
    let project_members = fixture
        .json(
            Method::GET,
            &format!("projects/{}/assets", id("project")),
            Value::Null,
        )
        .await;
    assert!(
        project_members["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|asset| asset["id"] == model)
    );
    let request = Request::builder()
        .uri(format!("/api/assets/{model}/content/cube.bin"))
        .header(header::RANGE, "bytes=2-5")
        .body(Body::empty())
        .unwrap();
    let (code, body) = fixture.bytes(request).await;
    assert_eq!(code, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, b"cdef");
    let request = Request::builder()
        .uri(format!("/api/assets/{model}/file?path=project.godot"))
        .body(Body::empty())
        .unwrap();
    assert!(fixture.bytes(request).await.0.is_client_error());
    let request = Request::builder()
        .uri(format!("/api/assets/{}/thumbnail", id("texture")))
        .body(Body::empty())
        .unwrap();
    let (code, body) = fixture.bytes(request).await;
    assert_eq!(code, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert!(body.starts_with(b"\x89PNG"));
    let target = id("texture");
    let relation_path = format!("assets/{model}/relations");
    let relation = json!({"kind":"related_to","target_id":target});
    let added = fixture
        .json(Method::POST, &relation_path, relation.clone())
        .await;
    assert!(
        added
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["origin"] == "manual" && r["target_id"] == target)
    );
    let after = fixture.json(Method::DELETE, &relation_path, relation).await;
    assert!(
        after
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["origin"] != "manual")
    );
    let moved = root.join("new_wood.png");
    std::fs::rename(root.join("wood.png"), &moved).unwrap();
    let linked = fixture
        .json(
            Method::POST,
            &format!("assets/{target}/relink"),
            json!({"path":moved}),
        )
        .await;
    assert_eq!(linked["id"], target);
    assert!(linked["path"].as_str().unwrap().ends_with("new_wood.png"));
}

#[tokio::test]
async fn uploaded_asset_keeps_curation_across_backup_and_restore() {
    let f = Fixture::new().await;
    let data = b"void main() {}";
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/import/file?name=water.glsl")
        .body(Body::from(&data[..]))
        .unwrap();
    let (code, response) = f.bytes(request).await;
    assert_eq!(
        code,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&response)
    );
    let upload: Value = serde_json::from_slice(&response).unwrap();
    let id = upload["id"].as_i64().unwrap();
    let path = format!("assets/{id}");
    let reimport = f
        .json(
            Method::POST,
            "import/path",
            json!({"path":upload["path"],"tags":["env/sea"]}),
        )
        .await;
    assert_eq!(reimport["items"][0]["id"], id);
    f.json(
        Method::POST,
        "tags",
        json!({"name":"environment/water","aliases":["ocean"],"color":"blue"}),
    )
    .await;
    let album = f
        .json(
            Method::POST,
            "collections",
            json!({"name":"approved", "tags":["ocean", "reviewed"]}),
        )
        .await;
    let album_path = format!("collections/{}", album["id"]);
    let cover_bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../examples/Harbor/Tidal Caustics.png"),
    )
    .unwrap();
    let (code, body) = f
        .bytes(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/{album_path}/covers?name=map.png"))
                .body(Body::from(cover_bytes.clone()))
                .unwrap(),
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    let cover_path = format!(
        "/api/{album_path}/covers/{}",
        serde_json::from_slice::<Value>(&body).unwrap()["id"]
    );
    f.json(
        Method::PATCH,
        "tags",
        json!({"name":"environment/water","new_name":"style/water","description":"group"}),
    )
    .await;
    let tags = f.json(Method::GET, "tags", Value::Null).await;
    let tag = tags
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "style/water")
        .unwrap();
    assert_eq!(tag["color"], "blue");
    assert!(
        tag["aliases"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "ocean")
    );
    let batch=f.json(Method::POST,"assets/batch",json!({"ids":[id],"add_tags":["style/water"],"rating":4,"favorite":true,"license":"CC0"})).await;
    assert_eq!(batch["updated"], 1);
    let patch = f
        .json(
            Method::PATCH,
            &path,
            json!({"name":"Stylized sea","rating_comment":"tileable","collections":["approved"]}),
        )
        .await;
    assert_eq!(patch["metadata"]["rating_comment"], "tileable");
    assert_eq!(patch["metadata"]["license"], "CC0");
    assert!(
        !patch["tags"]
            .as_array()
            .unwrap()
            .contains(&json!("reviewed"))
    );
    let albums = f
        .json(Method::GET, "collections?q=Prov&tag=ocean", Value::Null)
        .await;
    assert_eq!(albums.as_array().unwrap().len(), 1);
    assert_eq!(albums[0]["tags"], json!(["reviewed", "style/water"]));
    assert_eq!(albums[0]["count"], 1);
    let filters = json!({"kinds":["shader"],"tags_all":["style/water"],"favorite":true,"min_rating":4,"collection":"approved"});
    let search = f.json(Method::POST, "search", filters.clone()).await;
    assert_eq!(search["items"][0]["id"], id);
    let saved = f
        .json(
            Method::POST,
            "saved-queries",
            json!({"name":"review","query":filters}),
        )
        .await;
    let updated = f
        .json(
            Method::PATCH,
            &format!("saved-queries/{}", saved["id"]),
            json!({"name":"approved","query":{"min_rating":4}}),
        )
        .await;
    assert_eq!(updated["name"], "approved");
    let backup = f.json(Method::POST, "backup", json!({})).await;
    f.json(
        Method::PUT,
        &format!("{path}/rating"),
        json!({"rating":null}),
    )
    .await;
    assert!(f.json(Method::GET, &path, Value::Null).await["rating"].is_null());
    f.json(Method::DELETE, &album_path, Value::Null).await;
    f.json(Method::POST, "restore", json!({"path":backup["path"]}))
        .await;
    let restored = f.json(Method::GET, &path, Value::Null).await;
    assert_eq!(restored["rating"], 4);
    assert_eq!(restored["collections"], json!(["approved"]));
    let recovered = f.json(Method::GET, &album_path, Value::Null).await;
    assert_eq!(recovered["covers"][0]["name"], "map.png");
    assert_eq!(recovered["tags"], albums[0]["tags"]);
    assert_eq!(
        f.bytes(
            Request::builder()
                .uri(&cover_path)
                .body(Body::empty())
                .unwrap()
        )
        .await
        .1,
        cover_bytes
    );
    let exported = f.json(Method::GET, "export", Value::Null).await;
    assert!(exported.to_string().contains("Stylized sea"));
    let request = Request::builder()
        .uri("/api/export?format=csv")
        .body(Body::empty())
        .unwrap();
    let (status, csv) = f.bytes(request).await;
    assert_eq!(status, StatusCode::OK);
    assert!(String::from_utf8(csv).unwrap().contains("Stylized sea"));
    let request = Request::builder()
        .uri(format!("/api/{path}/file"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(f.bytes(request).await.1, data);
    f.json(Method::DELETE, &path, Value::Null).await;
    let request = Request::builder()
        .uri(format!("/api/{path}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(f.bytes(request).await.0, StatusCode::NOT_FOUND);
}
