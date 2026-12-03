mod download;
use crate::store::{SearchQuery, Store};
use crate::{imports::McpImports, indexer};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use download::Downloads;
use serde_json::{Value, json};
use std::io;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn tool(name: &str, description: &str, schema: Value) -> Value {
    json!({
        "name": name, "description": description, "inputSchema": schema,
        "annotations": {"readOnlyHint": true, "openWorldHint": false}
    })
}

fn permission_schema() -> Value {
    json!({"enum":["commercial","personal","none","unknown"]})
}
fn license_schema() -> Value {
    object(
        json!({"type":{"type":"string","description":"Use list_licenses for presets, or enter a custom name."},"statement":{"type":"string","description":"Exact attribution text; do not invent or paraphrase."},"permission":permission_schema(),"purchased":{"type":"boolean","description":"Local confirmed Proprietary purchase only; never granted by imports."}}),
        &["type"],
    )
}

fn search_filters() -> Value {
    let strings = json!({"type":"array","items":{"type":"string"}});
    object(
        json!({
            "q": {"type":"string"}, "kinds": strings, "permission":permission_schema(),
            "tags_all": strings, "tags_any": strings, "tags_not": strings,
            "include_descendants": {"type":"boolean","default":true},
            "min_rating": {"type":"integer","minimum":0,"maximum":5},
            "favorite": {"type":"boolean"}, "collection": {"type":"string"},
            "collection_id": {"type":"integer","minimum":1,"description":"Return members of this collection."}
        }),
        &[],
    )
}

fn tools(writable: bool) -> Vec<Value> {
    let id = json!({"type":"integer","minimum":1});
    let by_asset = object(json!({"asset_id": id}), &["asset_id"]);
    let limit = json!({"type":"integer","minimum":1,"maximum":200});
    let cursor =
        json!({"type":"string","description":"Pass next_cursor with the same query and sort."});
    let sort = json!({"enum":["updated","created","name","rating","size"]});
    let model_format = json!({"type":"string","enum":["original","glb"],"default":"original","description":"For GLB, all model members must have a ready artifact. Repeat the same model_format when continuing with a cursor."});
    let mut tools = vec![
        tool(
            "list_licenses",
            "List license type presets and default use permissions. Statements must come from the source.",
            object(json!({}), &[]),
        ),
        tool(
            "download_asset",
            "Download one asset and ATTRIBUTIONS.txt. Request model_format=glb to substitute a ready GLB. Decode Base64 chunks as for download_collection.",
            object(
                json!({"asset_id":id,"cursor":{"type":"string"},"chunk_bytes":{"type":"integer","maximum":download::MAX_CHUNK},"model_format":model_format}),
                &["asset_id"],
            ),
        ),
        tool(
            "search_assets",
            "Search assets by text, type, human rating, favorites and Boolean tag filters. Tags support namespace:path/child. Return items, total and next_cursor.",
            object(
                json!({
                    "query":{"oneOf":[{"type":"string"}, search_filters()]},
                    "limit":limit,"cursor":cursor,"sort":sort
                }),
                &[],
            ),
        ),
        tool(
            "get_asset",
            "Get the complete catalog record for an asset.",
            by_asset.clone(),
        ),
        tool(
            "get_asset_files",
            "List indexed files for an asset, including their file roles and physical paths.",
            by_asset.clone(),
        ),
        tool(
            "get_asset_relations",
            "List indexed relationships involving an asset.",
            by_asset,
        ),
        tool(
            "list_tags",
            "Discover shared tags, with separate asset (count) and collection_count totals.",
            object(json!({}), &[]),
        ),
        tool(
            "list_projects",
            "List engine project records. Use their IDs to browse project assets.",
            object(json!({"limit":limit,"cursor":cursor,"sort":sort}), &[]),
        ),
        tool(
            "get_project_assets",
            "List assets contained by an indexed project.",
            object(
                json!({"project_id":id,"offset":{"type":"integer","minimum":0},"limit":limit}),
                &["project_id"],
            ),
        ),
        tool(
            "list_collections",
            "Find collections by name substring (q) and/or exact tag, including empty collections. Returns IDs, tags, member and cover counts, and primary_cover_id.",
            object(
                json!({"q":{"type":"string"},"tag":{"type":"string"},"permission":permission_schema()}),
                &[],
            ),
        ),
        tool(
            "get_collection",
            "Read a collection and all cover descriptors in display order. To browse members, use search_assets with query.collection_id.",
            object(json!({"collection_id":id}), &["collection_id"]),
        ),
        tool(
            "download_collection",
            "Download the collection as ZIP bytes over stdio (manifest, indexed files, tags and ordered covers). Decode data as Base64 per chunk. Repeat with the same collection_id and next_cursor until null. A new download replaces the previous snapshot in this session.",
            object(
                json!({"collection_id":id,"cursor":{"type":"string","description":"Omit to start, otherwise pass next_cursor unchanged."},"chunk_bytes":{"type":"integer","minimum":1,"maximum":download::MAX_CHUNK,"default":12288},"model_format":model_format}),
                &["collection_id"],
            ),
        ),
        tool(
            "get_collection_cover",
            "Read one cover as MCP image content, using IDs from get_collection. No web server required.",
            object(
                json!({"collection_id":id,"cover_id":id}),
                &["collection_id", "cover_id"],
            ),
        ),
    ];
    if writable {
        let path = json!({"type":"string","description":"Absolute path on the server inside an allowed import root."});
        let tags = json!({"type":"array","items":{"type":"string"},"maxItems":128});
        let source = json!({"oneOf":[object(json!({"asset_id":id}), &["asset_id"]),object(json!({"path":path}), &["path"])]});
        let mut collection = object(
            json!({"name":{"type":"string"},"collection_id":id,"collection_tags":tags,"license":license_schema(),
            "members":{"type":"array","maxItems":1024,"items":source},"covers":{"type":"array","maxItems":16,"items":source}}),
            &[],
        );
        collection["oneOf"] = json!([{"required":["name"]},{"required":["collection_id"]}]);
        let job_id = json!({"type":"string","format":"uuid"});
        let writes = [
            tool(
                "start_catalog_share_import",
                "Start a resumable import of an Asset Atlas whole-catalog ZIP. PUT raw byte chunks to the returned HTTP path on the local Web service, then poll for the preview. Do not send ZIP bytes as tool arguments.",
                object(
                    json!({"filename":{"type":"string"},"size":{"type":"integer","minimum":1}}),
                    &["filename", "size"],
                ),
            ),
            tool(
                "get_catalog_share_import",
                "Get the current upload offset, progress, preview or result for an import task.",
                object(json!({"job_id":job_id}), &["job_id"]),
            ),
            tool(
                "confirm_catalog_share_import",
                "Queue the import only after the user approves the current preview. Pass its preview_revision; if it changes, get approval again.",
                object(
                    json!({"job_id":job_id,"preview_revision":{"type":"string"}}),
                    &["job_id", "preview_revision"],
                ),
            ),
            tool(
                "set_collection_license",
                "Set a collection's local license. Confirm purchase with the operator; a package is not proof.",
                object(
                    json!({"collection_id":id,"license":license_schema()}),
                    &["collection_id", "license"],
                ),
            ),
            tool(
                "set_asset_license",
                "Set a local asset override, or inherit_license=true to clear it. Optional license_source: member collection name (empty clears).",
                object(
                    json!({"asset_id":id,"license":license_schema(),"inherit_license":{"type":"boolean"},"license_source":{"type":"string"}}),
                    &["asset_id"],
                ),
            ),
            tool(
                "import_asset_path",
                "Index one regular file or a whole directory by reference. Optional asset tags and destination collection (name OR collection_id). Returns counts and up to 20 asset IDs. For a manifest use import_collection_package.",
                object(
                    json!({"path":path,"tags":tags,"license":license_schema(),"collection":{"type":"string"},"collection_id":id}),
                    &["path"],
                ),
            ),
            tool(
                "import_collection",
                "Create/reuse a named collection or append to collection_id. Members may be indexed asset IDs or local files/directories. Collection tags do not tag members. Ordered cover copies (PNG/JPEG/WebP) do not become members. Repeated imports preserve the primary cover.",
                collection,
            ),
            tool(
                "import_collection_package",
                r#"Import only files listed in a folder or ZIP manifest (default meta.import.json at the root). Include license type and verbatim statement; omit member license to inherit. Example: {"version":1,"name":"Harbor","license":{"type":"Unknown","statement":""},"collection_tags":["coast"],"covers":["cover.png"],"assets":[{"path":"models/ship.glb","tags":["prop"]}]}. Paths use / relative to the package root, even with a custom manifest. Returns collection_id, collection summary and scan counts. To send ZIP bytes use POST /api/import/package on the Web service."#,
                object(
                    json!({"path":path,"manifest":{"type":"string","description":"Optional package-relative metadata filename."}}),
                    &["path"],
                ),
            ),
        ];
        tools.extend(writes.into_iter().map(|mut t| {
            t["annotations"]["readOnlyHint"] = json!(t["name"] == "get_catalog_share_import");
            t
        }));
    }
    tools
}

fn id(args: &Value, key: &str) -> Result<i64> {
    args[key]
        .as_i64()
        .filter(|v| *v > 0)
        .with_context(|| format!("{key} must be a positive integer"))
}

fn limit(args: &Value) -> Result<u32> {
    match args.get("limit") {
        None => Ok(48),
        Some(value) => value
            .as_u64()
            .filter(|n| (1..=200).contains(n))
            .map(|n| n as u32)
            .context("limit must be between 1 and 200"),
    }
}

async fn search(store: &Store, args: &Value, projects: bool) -> Result<Value> {
    let mut search = match args.get("query") {
        None => SearchQuery::default(),
        Some(Value::String(text)) => SearchQuery {
            q: text.clone(),
            ..Default::default()
        },
        Some(filters) => {
            let fields = search_filters();
            for key in filters
                .as_object()
                .context("query must be text or a filter object")?
                .keys()
            {
                ensure!(
                    fields["properties"].get(key).is_some(),
                    "unknown search filter: {key}"
                );
            }
            serde_json::from_value(filters.clone())?
        }
    };
    if projects {
        search.kinds = vec!["project".to_owned()];
    }
    if let Some(sort) = args.get("sort") {
        search.sort = sort.as_str().context("sort must be a string")?.to_owned();
    }
    search.page_size = limit(args)?;
    if let Some(cursor) = args.get("cursor") {
        let (page, size) = cursor
            .as_str()
            .and_then(|c| c.split_once('/'))
            .context("invalid cursor")?;
        search.page = page.parse()?;
        let size: u32 = size.parse()?;
        ensure!(
            search.page > 0 && (1..=200).contains(&size),
            "invalid cursor"
        );
        ensure!(
            args.get("limit").is_none() || search.page_size == size,
            "limit must match the cursor"
        );
        search.page_size = size;
    }
    let page = store.search(search).await?;
    let mut result = serde_json::to_value(&page)?;
    let has_next = u64::from(page.page) * u64::from(page.page_size) < page.total as u64;
    result["next_cursor"] =
        json!(has_next.then(|| format!("{}/{}", page.page + 1, page.page_size)));
    Ok(result)
}

async fn call(
    store: &Store,
    writes: Option<&McpImports>,
    name: &str,
    args: &Value,
    downloads: &mut Downloads,
) -> Result<Value> {
    let writable = || writes.context("MCP imports are disabled");
    let value = match name {
        "start_catalog_share_import" => {
            writable()?;
            let job =
                crate::share::create_import(store, serde_json::from_value(args.clone())?).await?;
            let path = format!("/api/share/jobs/{}/upload", job.id);
            let mut value = serde_json::to_value(job)?;
            value["upload"] = json!({"method":"PUT","path":path,"content_type":"application/octet-stream","offset_header":"Upload-Offset","length_header":"Content-Length","max_chunk_bytes":crate::share::MAX_CHUNK});
            value
        }
        "get_catalog_share_import" | "confirm_catalog_share_import" => {
            writable()?;
            let id = args["job_id"].as_str().context("job_id is required")?;
            let job = if name == "get_catalog_share_import" {
                crate::share::import_job(store, id).await?
            } else {
                let preview_revision = args["preview_revision"]
                    .as_str()
                    .context("preview_revision is required")?
                    .to_owned();
                crate::share::confirm(store, id, crate::share::Confirm { preview_revision }).await?
            };
            serde_json::to_value(job)?
        }
        "import_asset_path" => {
            writable()?
                .asset(serde_json::from_value(args.clone())?)
                .await?
        }
        "import_collection" => {
            writable()?
                .collection(serde_json::from_value(args.clone())?)
                .await?
        }
        "import_collection_package" => {
            writable()?
                .package(serde_json::from_value(args.clone())?)
                .await?
        }
        "search_assets" | "list_projects" => search(store, args, name == "list_projects").await?,
        "get_asset" => {
            let id = id(args, "asset_id")?;
            let asset = store.get(id).await?;
            let model = asset.kind == "model";
            let mut value = serde_json::to_value(asset)?;
            if let Some(data) = downloads.data().filter(|_| model) {
                let mut tx = store.pool.begin().await?;
                value["model_glb"] = json!(crate::model_glb::status(&mut tx, data, id).await?.0);
            }
            value
        }
        "get_asset_files" => indexer::asset_files(store, id(args, "asset_id")?).await?,
        "get_asset_relations" => indexer::asset_relations(store, id(args, "asset_id")?).await?,
        "list_tags" => json!({"tags":store.tags().await?}),
        "list_collections" => {
            json!({"collections":store.collections(&serde_json::from_value(args.clone())?).await?})
        }
        "get_collection" => {
            serde_json::to_value(store.collection(id(args, "collection_id")?).await?)?
        }
        "download_collection" | "download_asset" => {
            downloads
                .chunk(store, args, name == "download_asset")
                .await?
        }
        "list_licenses" => crate::store::license_catalog(),
        "set_collection_license" => {
            writable()?;
            let cid = id(args, "collection_id")?;
            store
                .set_collection_license(cid, &serde_json::from_value(args["license"].clone())?)
                .await?;
            json!(store.collection(cid).await?)
        }
        "set_asset_license" => {
            writable()?;
            let patch = crate::store::AssetPatch {
                license: serde_json::from_value(args["license"].clone())?,
                inherit_license: serde_json::from_value::<Option<bool>>(
                    args["inherit_license"].clone(),
                )?
                .unwrap_or(false),
                license_source: serde_json::from_value(args["license_source"].clone())?,
                ..Default::default()
            };
            json!(store.update(id(args, "asset_id")?, patch).await?)
        }
        "get_collection_cover" => {
            let (mime, bytes) = store
                .cover_image(id(args, "collection_id")?, id(args, "cover_id")?)
                .await?;
            return Ok(
                json!({"content":[{"type":"image","mimeType":mime,"data":STANDARD.encode(bytes)}]}),
            );
        }
        "get_project_assets" => {
            let offset = match args.get("offset") {
                Some(v) => usize::try_from(
                    v.as_u64()
                        .context("offset must be a non-negative integer")?,
                )?,
                None => 0,
            };
            indexer::project_assets(
                store,
                id(args, "project_id")?,
                offset,
                limit(args)? as usize,
            )
            .await?
        }
        _ => bail!("unknown tool: {name}"),
    };
    let mut result = json!({"content":[{"type":"text","text":value.to_string()}]});
    if value.is_object() {
        result["structuredContent"] = value;
    }
    Ok(result)
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

async fn respond(
    store: &Store,
    writes: Option<&McpImports>,
    message: Value,
    initialized: &mut bool,
    downloads: &mut Downloads,
) -> Option<Value> {
    let id = &message["id"];
    let Some(method) = message["method"]
        .as_str()
        .filter(|_| message["jsonrpc"] == "2.0")
    else {
        return Some(error(id, -32600, "invalid JSON-RPC request"));
    };
    // A notification has no response, including notifications/initialized.
    message.get("id")?;
    let params = &message["params"];
    let result = match method {
        "initialize" => {
            let Some(requested) = params["protocolVersion"].as_str() else {
                return Some(error(id, -32602, "protocolVersion is required"));
            };
            *initialized = true;
            json!({
                "protocolVersion": if VERSIONS.contains(&requested) {requested} else {VERSIONS[0]},
                "capabilities":{"tools":{}},
                "serverInfo":{"name":"game-database","version":env!("CARGO_PKG_VERSION")}
            })
        }
        "ping" => json!({}),
        _ if !*initialized => return Some(error(id, -32002, "initialize the connection first")),
        "tools/list" => json!({"tools":tools(writes.is_some())}),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let Some(definition) = tools(writes.is_some())
                .into_iter()
                .find(|t| t["name"] == name)
            else {
                return Some(error(id, -32602, "unknown tool"));
            };
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            let Some(fields) = args.as_object() else {
                return Some(error(id, -32602, "arguments must be an object"));
            };
            if let Some(key) = fields
                .keys()
                .find(|key| definition["inputSchema"]["properties"].get(*key).is_none())
            {
                return Some(error(id, -32602, &format!("unknown argument: {key}")));
            }
            match call(store, writes, name, args, downloads).await {
                Ok(result) => result,
                Err(e) => {
                    json!({"isError":true,"content":[{"type":"text","text":format!("{e:#}")}]})
                }
            }
        }
        _ => return Some(error(id, -32601, "method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

pub async fn run(
    store: &Store,
    writes: Option<&McpImports>,
    data: &std::path::Path,
) -> io::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut output = tokio::io::stdout();
    let mut initialized = false;
    let mut downloads = Downloads::new(data);
    while let Some(line) = lines.next_line().await? {
        let response = match serde_json::from_str(&line) {
            Ok(message) => respond(store, writes, message, &mut initialized, &mut downloads).await,
            Err(_) => Some(error(&Value::Null, -32700, "invalid JSON")),
        };
        if let Some(response) = response {
            let mut bytes = serde_json::to_vec(&response)?;
            bytes.push(b'\n');
            output.write_all(&bytes).await?;
            output.flush().await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn request(store: &Store, method: &str, params: Value, initialized: &mut bool) -> Value {
        respond(
            store,
            None,
            json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}),
            initialized,
            &mut Downloads::default(),
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn agent_discovers_empty_collection_and_reads_only_the_requested_image() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("catalog.sqlite3"))
            .await
            .unwrap();
        let target = store
            .save_collection(None, "Harbor art", &["concept".into()], None)
            .await
            .unwrap()
            .summary
            .id;
        let other = store
            .save_collection(None, "Harbor models", &[], None)
            .await
            .unwrap()
            .summary
            .id;
        let bytes = include_bytes!("../../examples/Harbor/Tidal Caustics.png");
        let cover = store
            .add_cover(target, "Tidal Caustics.png", "image/png", bytes.to_vec())
            .await
            .unwrap();
        let mut ready = false;
        request(
            &store,
            "initialize",
            json!({"protocolVersion":"2025-11-25"}),
            &mut ready,
        )
        .await;
        let tool = |name: &str, args: Value| json!({"name":name,"arguments":args});
        let found = request(
            &store,
            "tools/call",
            tool("list_collections", json!({"q":"Harbor","tag":"concept"})),
            &mut ready,
        )
        .await;
        let matches = found["result"]["structuredContent"]["collections"]
            .as_array()
            .unwrap();
        assert_eq!(matches.len(), 1);
        let cid = &matches[0]["id"];
        let detail = request(
            &store,
            "tools/call",
            tool("get_collection", json!({"collection_id":cid})),
            &mut ready,
        )
        .await;
        let descriptor = &detail["result"]["structuredContent"]["covers"][0];
        assert_eq!(descriptor["name"], "Tidal Caustics.png");
        let image = request(
            &store,
            "tools/call",
            tool(
                "get_collection_cover",
                json!({"collection_id":cid,"cover_id":descriptor["id"]}),
            ),
            &mut ready,
        )
        .await;
        let block = &image["result"]["content"][0];
        assert_eq!(block["type"], "image");
        assert_eq!(block["mimeType"], "image/png");
        assert_eq!(
            STANDARD.decode(block["data"].as_str().unwrap()).unwrap(),
            bytes.as_slice()
        );
        let mismatch = request(
            &store,
            "tools/call",
            tool(
                "get_collection_cover",
                json!({"collection_id":other,"cover_id":cover}),
            ),
            &mut ready,
        )
        .await;
        assert_eq!(mismatch["result"]["isError"], true);
        store.pool.close().await;
    }
}
