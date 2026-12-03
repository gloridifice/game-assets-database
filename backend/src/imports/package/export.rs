//! Build a self-contained download from a consistent catalog snapshot. Only registered
//! files may supply bytes. Never walk a project directory or accept a client file path.
use super::*;
use crate::model_glb;
use sqlx::Row;
use std::collections::{BTreeMap, HashMap};
use zip::{ZipWriter, write::SimpleFileOptions};

struct SourceFile {
    path: PathBuf,
    checksum: String,
    size: u64,
}
struct Package {
    files: BTreeMap<String, SourceFile>,
    covers: Vec<(String, Vec<u8>)>,
    manifest: Vec<u8>,
    catalog: Vec<u8>,
    attributions: Vec<u8>,
}

pub(crate) struct Download {
    pub file: File,
    pub asset_ids: Vec<i64>,
}

pub(crate) async fn download_zip(store: &Store, id: i64) -> Result<Download> {
    build_zip(store, Some(id), None, None).await
}

pub(crate) async fn asset_zip(store: &Store, id: i64) -> Result<Download> {
    build_zip(store, None, Some(id), None).await
}

pub(crate) async fn download_model_zip(
    store: &Store,
    data: &Path,
    id: i64,
    single: bool,
) -> Result<Download> {
    build_zip(
        store,
        (!single).then_some(id),
        single.then_some(id),
        Some(data),
    )
    .await
}

async fn build_zip(
    store: &Store,
    id: Option<i64>,
    single_asset: Option<i64>,
    glb: Option<&Path>,
) -> Result<Download> {
    let mut tx = store.pool.begin().await?;
    let (name, tags, count, cover_count, collection_license): (
        String,
        String,
        i64,
        i64,
        Option<String>,
    ) = if let Some(aid) = single_asset {
        (
            sqlx::query_scalar("SELECT name FROM active_assets WHERE id=?")
                .bind(aid)
                .fetch_one(&mut *tx)
                .await?,
            "[]".into(),
            1,
            0,
            None,
        )
    } else {
        sqlx::query_as(
            "SELECT name,tag_list,count,cover_count,license FROM collection_summary WHERE id=?",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?
    };
    let collection_license: Option<License> = collection_license
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?;
    ensure!(
        count <= MAX_MEMBERS as i64 && cover_count <= MAX_COVERS as i64,
        "Collection exceeds package member/cover limits"
    );
    let cover_bytes: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(length(image)),0) FROM collection_covers WHERE collection_id=?",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    ensure!(
        cover_bytes <= MAX_COVER_BYTES as i64,
        "Collection exceeds 32 MiB of covers"
    );
    let rows = sqlx::query("SELECT name,mime_type,image FROM collection_covers WHERE collection_id=? ORDER BY position,id").bind(id).fetch_all(&mut *tx).await?;
    let mut covers = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let name: String = row.try_get("name")?;
        let ext = match row.try_get::<&str, _>("mime_type")? {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => bail!("Unsupported cover format"),
        };
        let leaf = name
            .rsplit(['/', '\\'])
            .next()
            .filter(|n| relative(n).is_ok())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("cover.{ext}"));
        covers.push((format!("covers/{}/{leaf}", i + 1), row.try_get("image")?));
    }
    let members = sqlx::query("SELECT a.id,a.name,a.kind,a.format,a.description,a.tag_list,a.rating,a.favorite,a.license,a.license_source,a.inherit_license
        FROM asset_detail a WHERE a.id IN (SELECT asset_id FROM collection_members WHERE collection_id=? UNION ALL SELECT ?) ORDER BY a.id")
        .bind(id).bind(single_asset).fetch_all(&mut *tx).await?;
    let mut artifacts = HashMap::new();
    let mut unavailable = Vec::new();
    if let Some(data) = glb {
        for row in &members {
            if row.try_get::<&str, _>("kind")? != "model" {
                continue;
            }
            let aid: i64 = row.try_get("id")?;
            let (status, file) = model_glb::status(&mut tx, data, aid).await?;
            if let Some(file) = file {
                artifacts.insert(aid, file);
            } else {
                unavailable.push(format!(
                    "#{aid} {} ({})",
                    row.try_get::<&str, _>("name")?,
                    status.state
                ));
            }
        }
        ensure!(
            unavailable.is_empty(),
            "GLB unavailable for: {}",
            unavailable.join(", ")
        );
    }
    // Different members may share a source file (a material map, or a glTF buffer).
    let rows = sqlx::query("SELECT f.asset_id,f.relative_path,f.role,f.size_bytes,f.checksum,f.missing,r.path,r.single_file,a.path AS asset_path FROM asset_files f JOIN index_sources r ON r.id=f.root_id JOIN active_assets a ON a.id=f.asset_id WHERE f.asset_id IN (SELECT asset_id FROM collection_members WHERE collection_id=? UNION ALL SELECT ?) ORDER BY f.asset_id,r.path,f.relative_path,f.role LIMIT 8193")
        .bind(id).bind(single_asset).fetch_all(&mut *tx).await?;
    ensure!(
        rows.len() <= 8192,
        "Too many registered files in collection"
    );
    // Co-locate nested/overlapping roots so relative references keep working. Never
    // expose parent directories above an indexed base in a portable entry name.
    let mut directories = HashSet::new();
    let mut directory_order = Vec::new();
    for row in &rows {
        let mut base = PathBuf::from(row.try_get::<&str, _>("path")?);
        if row.try_get::<bool, _>("single_file")? {
            ensure!(base.pop(), "Invalid single-file root");
        }
        if directories.insert(base.clone()) {
            directory_order.push(base);
        }
    }
    // Preserve the original member paths of single-root packages (and thus their
    // content-addressed snapshot identity on reimport). Namespace all files together
    // only if necessary, so relative references inside that source are not broken.
    let prefix_paths = directories.len() != 1
        || rows.iter().any(|row| {
            let rel: &str = row.get("relative_path");
            let top = rel.split('/').next().unwrap_or("");
            [
                DEFAULT_MANIFEST,
                "collection.json",
                "ATTRIBUTIONS.txt",
                "covers",
            ]
            .iter()
            .any(|reserved| top.eq_ignore_ascii_case(reserved))
        });
    // Reserve all groups before filtering model-only sidecars, so a substitution
    // cannot shift the directory prefix of another member.
    let top = |base: &Path| -> Result<PathBuf> {
        base.ancestors()
            .filter(|p| directories.contains(*p))
            .last()
            .map(Path::to_owned)
            .context("Missing source directory")
    };
    let mut bases = HashMap::new();
    for base in &directory_order {
        let n = bases.len() + 1;
        bases.entry(top(base)?).or_insert(n);
    }
    let mut files = BTreeMap::new();
    let mut names = HashSet::new();
    let mut member_files: HashMap<i64, Vec<(String, String)>> = HashMap::new();
    let mut raw_size = cover_bytes as u64;
    for row in rows {
        let aid: i64 = row.try_get("asset_id")?;
        let artifact = artifacts.get(&aid);
        let role: String = row.try_get("role")?;
        if artifact.is_some() && (role != "primary" || row.try_get::<bool, _>("missing")?) {
            continue;
        }
        let rel: String = row.try_get("relative_path")?;
        relative(&rel).with_context(|| format!("Asset {aid}: not a portable package path"))?;
        ensure!(
            !row.try_get::<bool, _>("missing")?,
            "Asset {aid} has a missing file: {rel}"
        );
        let root = PathBuf::from(row.try_get::<String, _>("path")?);
        ensure!(root.is_absolute(), "Asset {aid} has an invalid scan root");
        let single = row.try_get::<bool, _>("single_file")?;
        let base = if single {
            root.parent().context("Invalid single-file root")?
        } else {
            &root
        };
        let path = base.join(&rel);
        if artifact.is_some() && path != Path::new(row.try_get::<&str, _>("asset_path")?) {
            continue;
        }
        ensure!(
            !single || path == root,
            "Asset {aid} is outside its single-file root"
        );
        let base = top(base)?;
        let group = bases[&base];
        let within = path
            .strip_prefix(&base)?
            .to_str()
            .context("Invalid file name")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        let mut entry = if prefix_paths {
            format!("assets/{group}/{within}")
        } else {
            within
        };
        let (path, checksum, size) = if let Some(file) = artifact {
            entry = Path::new(&entry)
                .with_extension("glb")
                .to_str()
                .context("Invalid GLB package path")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            (file.path.clone(), file.checksum.clone(), file.size)
        } else {
            (
                path,
                row.try_get::<String, _>("checksum")?,
                u64::try_from(row.try_get::<i64, _>("size_bytes")?)?,
            )
        };
        relative(&entry)?;
        if let Some(existing) = files.get(&entry) {
            let existing: &SourceFile = existing;
            ensure!(
                glb.is_none() || (existing.path == path && existing.checksum == checksum),
                "GLB package filename collision: {entry}"
            );
        } else {
            ensure!(
                names.insert(entry.to_lowercase()),
                "Case-insensitive filename collision: {entry}"
            );
            ensure!(
                size <= MAX_FILE && size <= MAX_EXPANDED - raw_size,
                "Package exceeds file or expanded size limit"
            );
            raw_size += size;
            files.insert(
                entry.clone(),
                SourceFile {
                    path,
                    checksum,
                    size,
                },
            );
        }
        member_files.entry(aid).or_default().push((role, entry));
    }
    for name in &names {
        ensure!(
            !name
                .match_indices('/')
                .any(|(i, _)| names.contains(&name[..i])),
            "File/directory collision in ZIP: {name}"
        );
    }
    tx.commit().await?;
    let mut assets = Vec::new();
    let mut asset_ids = Vec::with_capacity(members.len());
    let mut catalog = Vec::new();
    let mut statements: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    if id.is_some() {
        statements
            .entry(
                collection_license
                    .as_ref()
                    .map(|l| l.statement.clone())
                    .unwrap_or_default(),
            )
            .or_default()
            .insert(format!("Collection: {name}"));
    }
    for row in members {
        let aid: i64 = row.try_get("id")?;
        asset_ids.push(aid);
        let tags: Vec<String> = serde_json::from_str(row.try_get("tag_list")?)?;
        let mut refs = member_files.remove(&aid).with_context(|| {
            format!("Asset {aid} has no registered files; index or relink it first")
        })?;
        refs.sort();
        refs.dedup();
        let effective: Option<License> = row
            .try_get::<Option<&str>, _>("license")?
            .map(serde_json::from_str)
            .transpose()?;
        let portable = effective.as_ref().map(|l| l.normalized(true)).transpose()?;
        let inherited_here = id.is_some()
            && row.try_get::<bool, _>("inherit_license")?
            && row.try_get::<Option<&str>, _>("license_source")? == Some(name.as_str());
        statements
            .entry(
                effective
                    .as_ref()
                    .map(|l| l.statement.clone())
                    .unwrap_or_default(),
            )
            .or_default()
            .extend(refs.iter().map(|(_, path)| path.clone()));
        // A file may also have been indexed under an overlapping root. Only one primary
        // becomes a manifest member. The inventory records every role, including PBR maps.
        if let Some((_, path)) = refs.iter().find(|(r, _)| r == "primary") {
            let mut entry = json!({"path":path,"tags":tags});
            if !inherited_here {
                entry["license"] = portable
                    .as_ref()
                    .map(|l| json!(l))
                    .unwrap_or_else(|| json!({"type":"Unknown"}));
            }
            assets.push(entry);
        } else {
            ensure!(
                row.try_get::<&str, _>("format")? == "pbr",
                "Asset {aid} has no registered primary file"
            );
        }
        let inventory = refs
            .iter()
            .map(|(role, path)| {
                let mut item = json!({"role":role,"path":path});
                if glb.is_some() {
                    let file = &files[path];
                    item["size_bytes"] = json!(file.size);
                    item["checksum"] = json!(file.checksum);
                }
                item
            })
            .collect::<Vec<_>>();
        let format = if artifacts.contains_key(&aid) {
            "glb"
        } else {
            row.try_get::<&str, _>("format")?
        };
        catalog.push(json!({
            "id":aid, "name":row.try_get::<&str,_>("name")?, "kind":row.try_get::<&str,_>("kind")?,
            "format":format, "description":row.try_get::<&str,_>("description")?,
            "tags":tags, "rating":row.try_get::<i64,_>("rating")?, "favorite":row.try_get::<bool,_>("favorite")?,
            "license":portable, "files":inventory
        }));
    }
    let manifest = serde_json::to_vec_pretty(
        &json!({"version":1,"name":name,"license":collection_license.as_ref().map(|l|l.normalized(true)).transpose()?,"collection_tags":serde_json::from_str::<Vec<String>>(&tags)?,"covers":covers.iter().map(|(n,_)|n).collect::<Vec<_>>(),"assets":assets}),
    )?;
    Manifest::read(manifest.as_slice(), DEFAULT_MANIFEST)?;
    ensure!(
        files.len() + covers.len() + 3 <= 8192,
        "Package exceeds ZIP entry limit"
    );
    let package = Package {
        files,
        covers,
        manifest,
        attributions: statements
            .into_iter()
            .map(|(text, paths)| {
                format!(
                    "{}\n\n{}\n",
                    paths.into_iter().collect::<Vec<_>>().join("\n"),
                    if text.is_empty() {
                        "[未提供声明 / No attribution statement provided]"
                    } else {
                        &text
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes(),
        catalog: serde_json::to_vec(&json!({"collection_id":id,"members":catalog}))?,
    };
    let file = tokio::task::spawn_blocking(move || package.write()).await??;
    store.require_active_download(id, &asset_ids).await?;
    Ok(Download { file, asset_ids })
}

impl Package {
    fn write(self) -> Result<File> {
        let mut zip = ZipWriter::new(tempfile::tempfile()?);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in [
            (DEFAULT_MANIFEST.to_string(), self.manifest),
            ("collection.json".to_owned(), self.catalog),
            ("ATTRIBUTIONS.txt".to_owned(), self.attributions),
        ]
        .into_iter()
        .chain(self.covers)
        {
            zip.start_file(name, options)?;
            zip.write_all(&bytes)?;
        }
        let mut buffer = vec![0; 64 * 1024];
        for (name, source) in self.files {
            let canonical = source
                .path
                .canonicalize()
                .with_context(|| format!("Missing indexed file: {name}"))?;
            ensure!(
                Path::new(&crate::indexer::local_path(&canonical)) == source.path
                    && canonical.is_file(),
                "Indexed path changed or is not a regular file: {name}"
            );
            let file = File::open(canonical)?;
            ensure!(
                file.metadata()?.len() == source.size,
                "File size changed; rescan before downloading {name}"
            );
            zip.start_file(&name, options)?;
            let mut reader = file.take(source.size + 1);
            let mut digest = blake3::Hasher::new();
            let mut size = 0;
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                digest.update(&buffer[..n]);
                zip.write_all(&buffer[..n])?;
            }
            ensure!(
                size == source.size && digest.finalize().to_hex().as_str() == source.checksum,
                "File contents changed; rescan before downloading {name}"
            );
        }
        let file = zip.finish()?;
        ensure!(
            file.metadata()?.len() <= MAX_ZIP_BYTES,
            "Compressed ZIP exceeds 128 MiB"
        );
        Ok(file)
    }
}
