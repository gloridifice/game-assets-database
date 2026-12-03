#[path = "support/catalog_share.rs"]
mod catalog_share;

use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};

struct Client {
    child: Child,
    output: BufReader<ChildStdout>,
}
impl Client {
    fn start(data: &Path, allowed: Option<&Path>) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_game-database"));
        cmd.arg("mcp")
            .env("GAME_DATABASE_DATA_DIR", data)
            .env_remove("GAME_DATABASE_MCP_IMPORT_ROOTS");
        if let Some(dir) = allowed {
            cmd.env("GAME_DATABASE_MCP_IMPORT_ROOTS", dir);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self { child, output };
        let init = client.rpc("initialize", json!({"protocolVersion":"2025-11-25"}));
        assert!(
            init["result"]["capabilities"]["tools"].is_object(),
            "{init}"
        );
        client
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        writeln!(
            self.child.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
        )
        .unwrap();
        let mut response = String::new();
        self.output.read_line(&mut response).unwrap();
        serde_json::from_str(&response).unwrap()
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name":tool,"arguments":args}))
    }
    fn success(&mut self, tool: &str, args: Value) -> Value {
        let r = self.call(tool, args);
        assert!(r["result"]["structuredContent"].is_object(), "{r}");
        r["result"]["structuredContent"].clone()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

#[test]
fn writes_require_an_explicit_import_root_and_cannot_read_its_siblings() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("catalog");
    let folder = tmp.path().join("ok");
    fs::create_dir(&folder).unwrap();
    let valid = folder.join("inside.obj");
    let outside = tmp.path().join("outside.obj");
    fs::write(&valid, "v 0 0 0").unwrap();
    fs::write(&outside, "v 1 0 0").unwrap();
    let mut ro = Client::start(&data, None);
    assert!(
        ro.rpc("tools/list", json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true)
    );
    assert_eq!(
        ro.call("import_asset_path", json!({"path":valid}))["error"]["code"],
        -32602
    );
    let mut rw = Client::start(&data, Some(&folder));
    let r = rw.call("import_asset_path", json!({"path":outside}));
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert_eq!(rw.success("search_assets", json!({}))["total"], 0);
    rw.success("import_asset_path", json!({"path":valid}));
    assert_eq!(ro.success("search_assets", json!({}))["total"], 1);
}

#[tokio::test]
async fn stdio_hides_trashed_records_and_rejects_an_existing_download_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("catalog");
    let root = tmp.path().join("originals");
    fs::create_dir(&root).unwrap();
    let file = root.join("hidden.obj");
    fs::write(&file, b"v 1 2 3\n").unwrap();
    let mut writer = Client::start(&data, Some(&root));
    let imported = writer.success(
        "import_asset_path",
        json!({"path": file,"collection":"MCP snapshot"}),
    );
    let id = imported["asset_ids"][0].as_i64().unwrap();
    let collection = &imported["collection_id"];
    let mut reader = Client::start(&data, None);
    let first = reader.success(
        "download_collection",
        json!({"collection_id":collection,"chunk_bytes":1}),
    );
    assert!(first["next_cursor"].is_string());

    // Simulate a move committed by another client while this stdio reader stays open.
    let db = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(data.join("catalog.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO asset_trash (asset_id) VALUES (?)")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        reader.success(
            "search_assets",
            json!({"query":{"q":"hidden"},"sort":"relevance"})
        )["total"],
        0
    );
    assert_eq!(
        reader.success("get_collection", json!({"collection_id":collection}))["count"],
        0
    );
    for name in [
        "get_asset",
        "get_asset_files",
        "get_asset_relations",
        "download_asset",
    ] {
        let reply = reader.call(name, json!({"asset_id":id}));
        assert_eq!(reply["result"]["isError"], true, "{name}: {reply}");
    }
    let reply = reader.call(
        "download_collection",
        json!({"collection_id":collection,"cursor":first["next_cursor"]}),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    reader.success("download_collection", json!({"collection_id":collection}));
    assert_eq!(fs::read(&file).unwrap(), b"v 1 2 3\n");
}

#[test]
fn read_only_download_streams_one_complete_reimportable_snapshot() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::io::{Cursor, Read};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("source");
    let data = tmp.path().join("catalog");
    fs::create_dir_all(root.join("a")).unwrap();
    fs::create_dir(root.join("b")).unwrap();
    let png = include_bytes!("../../examples/Harbor/Tidal Caustics.png");
    fs::write(root.join("art.png"), png).unwrap();
    fs::write(root.join("a/model.obj"), b"first").unwrap();
    fs::write(root.join("b/model.obj"), b"second").unwrap();
    fs::write(root.join("private.txt"), b"not a member").unwrap();
    let notice = "© 海港 Studio\r\n  Source: harbour.example  ";
    let override_text = "Model B · CC BY 4.0\nOriginal author";
    fs::write(root.join("meta.import.json"),json!({"name":"Port","license":{"type":"Proprietary","purchased":true,"permission":"commercial","statement":notice},"collection_tags":["coast"],"covers":["art.png"],"assets":[{"path":"a/model.obj","tags":["prop"]},{"path":"b/model.obj","license":{"type":"CC-BY-4.0","statement":override_text}}]}).to_string()).unwrap();
    let mut rw = Client::start(&data, Some(&root));
    let cid =
        rw.success("import_collection_package", json!({"path":root}))["collection_id"].clone();
    let mut ro = Client::start(&data, None);
    let imported = ro.success("get_collection", json!({"collection_id":cid}));
    assert_eq!(imported["license"]["permission"], "unknown");
    rw.success("set_collection_license",json!({"collection_id":cid,"license":{"type":"Proprietary","purchased":true,"statement":notice}}));
    let assets = ro.success(
        "search_assets",
        json!({"query":{"permission":"commercial"}}),
    );
    assert_eq!(assets["total"], 2);
    let inherited = assets["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["inherit_license"] == true)
        .unwrap();
    let single = ro.success("download_asset", json!({"asset_id":inherited["id"]}));
    let mut single = zip::ZipArchive::new(Cursor::new(
        STANDARD.decode(single["data"].as_str().unwrap()).unwrap(),
    ))
    .unwrap();
    let mut text = String::new();
    single
        .by_name("ATTRIBUTIONS.txt")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert!(text.contains(notice) && !text.contains(override_text));
    let args = json!({"collection_id":cid,"chunk_bytes":32768});
    let mut part = ro.success("download_collection", args.clone());
    assert!(part["next_cursor"].is_string());
    let stray = ro.call(
        "download_collection",
        json!({"collection_id": cid.as_i64().unwrap()+1, "cursor":part["next_cursor"]}),
    );
    assert_eq!(stray["result"]["isError"], true);
    fs::remove_file(root.join("a/model.obj")).unwrap();
    let mut bytes = vec![];
    loop {
        assert_eq!(part["offset"], bytes.len());
        bytes.extend(STANDARD.decode(part["data"].as_str().unwrap()).unwrap());
        let Some(cursor) = part["next_cursor"].as_str() else {
            break;
        };
        part = ro.success(
            "download_collection",
            json!({"collection_id":cid,"cursor":cursor,"chunk_bytes":32768}),
        );
    }
    assert_eq!(part["total_bytes"], bytes.len());
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
    let mut entry = |name: &str| {
        let mut v = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut v).unwrap();
        v
    };
    let m: Value = serde_json::from_slice(&entry("meta.import.json")).unwrap();
    assert_eq!(m["license"]["purchased"], false);
    let text = String::from_utf8(entry("ATTRIBUTIONS.txt")).unwrap();
    assert!(text.contains(&format!("a/model.obj\n\n{notice}")));
    assert!(text.contains(&format!("b/model.obj\n\n{override_text}")));
    assert_eq!(m["collection_tags"], json!(["coast"]));
    assert_eq!(entry(m["covers"][0].as_str().unwrap()), png.as_slice());
    assert_eq!(m["assets"].as_array().unwrap().len(), 2);
    for a in m["assets"].as_array().unwrap() {
        let path = a["path"].as_str().unwrap();
        if path.ends_with("a/model.obj") {
            assert_eq!(a["tags"], json!(["prop"]));
            assert_eq!(entry(path), b"first");
        } else {
            assert!(path.ends_with("b/model.obj"));
            assert_eq!(entry(path), b"second");
        }
    }
    assert!(!zip.file_names().any(|s| s.contains("private.txt")));
    assert_eq!(
        ro.call("download_collection", args)["result"]["isError"],
        true
    );
    let archive = root.join("download.zip");
    fs::write(&archive, bytes).unwrap();
    let mut fresh = Client::start(&tmp.path().join("other-catalog"), Some(&root));
    let imported = fresh.success("import_collection_package", json!({"path":archive}));
    assert_eq!(
        fresh.success(
            "search_assets",
            json!({"query":{"permission":"commercial"}})
        )["total"],
        1
    );
    assert_eq!(imported["collection"]["count"], 2);
    assert_eq!(imported["collection"]["cover_count"], 1);
}

#[test]
fn an_asset_keeps_one_license_source_across_collections_and_reimports() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("pack");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("model.obj"), "v 1 2 3").unwrap();
    fs::write(root.join("meta.import.json"),json!({"name":"Source","license":{"type":"MIT"},"assets":[{"path":"model.obj","license":{"type":"Trial EULA","permission":"personal"}}]}).to_string()).unwrap();
    let mut cli = Client::start(&tmp.path().join("catalog"), Some(&root));
    let package = json!({"path":root});
    let cid = cli.success("import_collection_package", package.clone())["collection_id"].clone();
    let aid = cli.success("search_assets", json!({"query":{"permission":"personal"}}))["items"][0]
        ["id"]
        .clone();
    let other=cli.success("import_collection",json!({"name":"Board","license":{"type":"Proprietary","permission":"none"},"members":[{"asset_id":aid}]}))["collection_id"].clone();
    let a = cli.success(
        "set_asset_license",
        json!({"asset_id":aid,"inherit_license":true}),
    );
    assert_eq!(a["license_source"], "Source");
    assert_eq!(a["license"]["permission"], "commercial");
    cli.success("import_collection_package", package);
    assert_eq!(
        cli.success(
            "search_assets",
            json!({"query":{"collection_id":other,"permission":"commercial"}})
        )["total"],
        1
    );
    cli.success(
        "set_asset_license",
        json!({"asset_id":aid,"license_source":"Board"}),
    );
    assert_eq!(
        cli.success(
            "search_assets",
            json!({"query":{"collection_id":cid,"permission":"none"}})
        )["total"],
        1
    );
    assert_eq!(
        cli.success("list_collections", json!({"permission":"none"}))["collections"][0]["id"],
        other
    );
    cli.success(
        "set_asset_license",
        json!({"asset_id":aid,"license_source":""}),
    );
    assert_eq!(
        cli.success("search_assets", json!({"query":{"permission":"unknown"}}))["total"],
        1
    );
}

#[test]
fn custom_manifest_is_root_relative_and_collection_writes_are_additive() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("pack");
    fs::create_dir_all(root.join("plans")).unwrap();
    fs::write(root.join("water.gdshader"), "shader_type spatial;").unwrap();
    fs::write(root.join("ignored.txt"), "draft").unwrap();
    let cover = root.join("art.png");
    image::RgbImage::new(2, 2).save(&cover).unwrap();
    let meta = root.join("plans/selection.json");
    let mut m = json!({"name":"Selection","collection_tags":["published"],"covers":["art.png"],"assets":[{"path":"water.gdshader","tags":["water"]}]});
    let args = json!({"path":root,"manifest":"plans/selection.json"});
    let mut cli = Client::start(&tmp.path().join("catalog"), Some(&root));
    // A bad later entry must not cause a partial import or a fallback directory scan.
    fs::write(tmp.path().join("outside.txt"), "outside").unwrap();
    m["assets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":"../outside.txt"}));
    fs::write(&meta, m.to_string()).unwrap();
    let denied = cli.call("import_collection_package", args.clone());
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    assert_eq!(cli.success("search_assets", json!({}))["total"], 0);
    m["assets"].as_array_mut().unwrap().pop();
    fs::write(&meta, m.to_string()).unwrap();
    let c = cli.success("import_collection_package", args);
    let cid = &c["collection_id"];
    let assets = cli.success("search_assets", json!({}));
    assert_eq!(assets["total"], 1);
    assert_eq!(assets["items"][0]["tags"], json!(["water"]));
    assert_eq!(c["collection"]["tags"], json!(["published"]));
    let aid = &assets["items"][0]["id"];

    // Reference the same image by asset ID this time. Copying a cover does not add that member.
    let img = cli.success("import_asset_path", json!({"path":cover,"tags":["image"]}));
    let update = json!({"collection_id":cid,"members":[{"asset_id":aid}],"collection_tags":["reviewed"],"covers":[{"asset_id":img["asset_ids"][0]}]});
    let merged = cli.success("import_collection", update);
    let summary = &merged["collection"];
    assert_eq!(summary["count"], 1);
    assert_eq!(summary["cover_count"], 1);
    assert_eq!(
        summary["primary_cover_id"],
        c["collection"]["primary_cover_id"]
    );
    assert_eq!(summary["tags"], json!(["published", "reviewed"]));
    let r = cli.success(
        "import_asset_path",
        json!({"path":root.join("ignored.txt"),"collection_id":cid,"tags":["draft"]}),
    );
    assert_eq!(r["collection_id"], *cid);
    assert_eq!(
        cli.success("get_collection", json!({"collection_id":cid}))["count"],
        2
    );
}
