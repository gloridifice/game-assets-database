use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
};

use anyhow::{Context, Result, ensure};
use sqlx::{Row, SqlitePool};
use tokio::runtime::Handle;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::format::*;
use crate::{imports::portable_path, indexer::local_path, store::License};

struct Source {
    path: PathBuf,
    base: PathBuf,
    single: bool,
    id: i64,
    size: u64,
    checksum: String,
}

pub(super) async fn write(
    pool: &SqlitePool,
    id: &str,
    destination: PathBuf,
    progress: impl Fn(u64, u64) + Send + 'static,
) -> Result<u64> {
    let mut tx = pool.begin().await?;
    let collections = sqlx::query("SELECT c.id,c.name,l.license FROM active_collections c LEFT JOIN collection_licenses l ON l.collection_id=c.id ORDER BY c.id")
        .fetch_all(&mut *tx).await?.into_iter().map(|r| -> Result<_> {
            Ok(Collection { id:r.get(0), name:r.get(1), license:license(r.get(2))? })
        }).collect::<Result<Vec<_>>>()?;
    let active_collections: HashSet<_> = collections.iter().map(|c| c.id).collect();
    let covers = sqlx::query("SELECT c.id,c.collection_id,c.position,c.name,c.mime_type,length(c.image) FROM collection_covers c JOIN active_collections a ON a.id=c.collection_id ORDER BY c.collection_id,c.position,c.id")
        .fetch_all(&mut *tx).await?.into_iter().map(|r| -> Result<_> {
            let id = r.get(0);
            let mime: String = r.get(4);
            let ext = match mime.as_str() { "image/png" => "png", "image/jpeg" => "jpg", "image/webp" => "webp", _ => anyhow::bail!("Unsupported cover format: {mime}") };
            Ok(CoverEntry { id, collection:r.get(1), position:r.get(2), name:r.get(3), entry:format!("covers/{id}.{ext}"), mime, size:r.get::<i64,_>(5).try_into()? })
        }).collect::<Result<Vec<_>>>()?;
    let rows = sqlx::query("SELECT a.*, al.license AS override, ls.collection_id AS source, cl.license AS source_license FROM active_assets a LEFT JOIN asset_licenses al ON al.asset_id=a.id LEFT JOIN license_sources ls ON ls.asset_id=a.id LEFT JOIN collection_licenses cl ON cl.collection_id=ls.collection_id ORDER BY a.id")
        .fetch_all(&mut *tx).await?;
    let active_assets: HashSet<i64> = rows.iter().map(|r| r.get("id")).collect();
    let mut inventory = HashMap::<_, Vec<_>>::new();
    for (a,o,p,k,s,c) in sqlx::query_as::<_,(i64,i64,String,String,i64,i64)>("SELECT i.asset_id,i.ordinal,i.path,i.kind,i.size_bytes,i.compressed_bytes FROM archive_members i JOIN active_assets a ON a.id=i.asset_id ORDER BY i.asset_id,i.ordinal").fetch_all(&mut *tx).await? {
        inventory.entry(a).or_default().push((o,p,k,s,c));
    }
    let file_rows = sqlx::query("SELECT f.*,r.path,r.single_file,a.kind,a.format FROM asset_files f JOIN index_sources r ON r.id=f.root_id JOIN active_assets a ON a.id=f.asset_id ORDER BY f.asset_id,r.path,f.relative_path,f.role")
        .fetch_all(&mut *tx).await?;
    let source_base = |row: &sqlx::sqlite::SqliteRow| -> Result<(PathBuf, PathBuf, bool)> {
        let root = PathBuf::from(row.get::<String, _>("path"));
        ensure!(root.is_absolute(), "Invalid registered source");
        let single = row.get("single_file");
        let base = if single {
            root.parent().context("Invalid single-file root")?.into()
        } else {
            root.clone()
        };
        Ok((base, root, single))
    };
    let dirs = file_rows
        .iter()
        .map(|r| source_base(r).map(|p| p.0))
        .collect::<Result<HashSet<_>>>()?;
    let groups = dirs
        .iter()
        .filter(|d| !d.ancestors().skip(1).any(|p| dirs.contains(p)))
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .enumerate()
        .map(|(i, d)| (d, i + 1))
        .collect::<HashMap<_, _>>();
    let mapped = |path: &Path| -> Option<String> {
        let (base, n) = path
            .ancestors()
            .find_map(|p| groups.get(p).map(|n| (p, n)))?;
        let relative = path.strip_prefix(base).ok()?;
        Some(if relative.as_os_str().is_empty() {
            format!("files/{n}")
        } else {
            format!(
                "files/{n}/{}",
                relative.to_str()?.replace(std::path::MAIN_SEPARATOR, "/")
            )
        })
    };
    let mut sources = BTreeMap::<String, Source>::new();
    let mut roles = Vec::new();
    let mut role_set = HashSet::new();
    for row in &file_rows {
        let asset: i64 = row.get("asset_id");
        let role: String = row.get("role");
        let rel: &str = row.get("relative_path");
        let (base, root, single) = source_base(row)?;
        // A Unity project is represented by its directory, not a downloadable primary file.
        if role == "primary"
            && row.get::<&str, _>("kind") == "project"
            && row.get::<&str, _>("format") == "unity"
        {
            continue;
        }
        portable_path(rel)?;
        let path = base.join(rel);
        ensure!(
            !single || path == root,
            "Invalid registered file for asset {asset}: {rel}"
        );
        if row.get::<bool, _>("missing") {
            return Err(MissingFile(format!("asset {asset}: {rel}")).into());
        }
        let entry = mapped(&path).context("Cannot map registered file")?;
        let size = row.get::<i64, _>("size_bytes").try_into()?;
        let checksum: String = row.get("checksum");
        let id = sources.len() as i64 + 1;
        let source = sources.entry(entry.clone()).or_insert_with(|| Source {
            path: path.clone(),
            base: base.clone(),
            single,
            id,
            size,
            checksum: checksum.clone(),
        });
        ensure!(
            source.path == path
                && source.size == size
                && (source.checksum.is_empty()
                    || checksum.is_empty()
                    || source.checksum == checksum),
            "Conflicting file registrations: {entry}; rescan the source"
        );
        if source.checksum.is_empty() {
            source.checksum = checksum;
        }
        if role_set.insert((asset, source.id, role.clone())) {
            roles.push(AssetFile {
                asset,
                file: source.id,
                role: role.clone(),
            });
        }
    }
    // Hand-authored model covers are not separate assets; put them at the same
    // relative location the preview endpoint looks up on the receiver.
    let sidecars: Vec<_> = rows
        .iter()
        .filter(|r| r.get::<&str, _>("kind") == "model")
        .filter_map(|r| {
            let path = PathBuf::from(r.get::<String, _>("path"));
            let entry = mapped(&path)?;
            if !sources.contains_key(&entry) {
                return None;
            }
            let sidecar = path
                .parent()?
                .join(".previews")
                .join(format!("{}.png", path.file_stem()?.to_str()?));
            Some((entry, sidecar))
        })
        .collect();
    for (primary, path) in sidecars {
        let parent = Path::new(&primary)
            .parent()
            .context("Invalid model location")?;
        let entry = format!(
            "{}/.previews/{}",
            parent.to_str().context("Invalid model directory")?,
            path.file_name()
                .and_then(|s| s.to_str())
                .context("Invalid model cover name")?
        )
        .replace('\\', "/");
        if sources.contains_key(&entry) {
            continue;
        }
        // The size/regular-file check and read are repeated while writing.
        let size = match tokio::fs::metadata(&path).await {
            Ok(m) if m.is_file() => m.len(),
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        let id = sources.len() as i64 + 1;
        let base = path
            .parent()
            .and_then(Path::parent)
            .context("Invalid model cover location")?
            .into();
        sources.insert(
            entry,
            Source {
                path,
                base,
                single: false,
                id,
                size,
                checksum: String::new(),
            },
        );
    }
    let mut first_primary = HashMap::new();
    let file_by_id: HashMap<_, _> = sources
        .iter()
        .map(|(entry, source)| (source.id, entry.as_str()))
        .collect();
    for f in &roles {
        if f.role == "primary" {
            first_primary.entry(f.asset).or_insert(file_by_id[&f.file]);
        }
    }
    let active_projects: HashSet<_> = rows
        .iter()
        .filter(|r| r.get::<&str, _>("kind") == "project")
        .filter_map(|r| mapped(Path::new(r.get::<&str, _>("path"))))
        .collect();
    let mut assets = Vec::with_capacity(rows.len());
    for row in rows {
        let aid = row.get("id");
        let path: String = row.get("path");
        let kind: String = row.get("kind");
        let format: String = row.get("format");
        let mut metadata: serde_json::Value = serde_json::from_str(row.get("metadata"))?;
        let object = metadata.as_object_mut().context("Invalid asset metadata")?;
        if !path.is_empty()
            && object.get("status").and_then(serde_json::Value::as_str) == Some("missing")
        {
            return Err(MissingFile(format!("asset {aid}: {}", row.get::<&str, _>("name"))).into());
        }
        let mut path_field = |field: &str| {
            object
                .remove(field)
                .and_then(|p| mapped(Path::new(p.as_str()?)))
        };
        let project_file = path_field("project_file").filter(|p| active_projects.contains(p));
        let project_path = path_field("project_path");
        let unity_target = path_field("unity_target").filter(|p| sources.contains_key(p));
        for key in LOCAL_KEYS.iter().copied().chain(["model_thumbnail"]) {
            object.remove(key);
        }
        let location = if format == "pbr" {
            path.strip_prefix("pbr:")
                .and_then(|p| mapped(Path::new(p)))
                .map(Location::Material)
        } else if kind == "project" && format == "unity" {
            mapped(Path::new(&path)).map(Location::Directory)
        } else {
            mapped(Path::new(&path))
                .filter(|p| sources.contains_key(p))
                .or_else(|| first_primary.get(&aid).map(|p| (*p).to_owned()))
                .map(Location::File)
        };
        let preview = row.get::<Option<String>, _>("preview_url").and_then(|p| {
            if external(&p) {
                return Some(Preview::External(p));
            }
            let id: i64 = p
                .strip_prefix("/api/assets/")?
                .split_once("/thumbnail")?
                .0
                .parse()
                .ok()?;
            active_assets
                .contains(&id)
                .then_some(Preview::Thumbnail(id))
        });
        let source: Option<i64> = row.get("source");
        let license_source = source.filter(|s| active_collections.contains(s));
        let terms = row.get::<Option<String>, _>("override").or_else(|| {
            if source.is_some() && license_source.is_none() {
                row.get("source_license")
            } else {
                None
            }
        });
        assets.push(Asset {
            id: aid,
            name: row.get("name"),
            kind,
            description: row.get("description"),
            format,
            size_bytes: row.get("size_bytes"),
            rating: row.get("rating"),
            favorite: row.get("favorite"),
            metadata,
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
            location,
            project_file,
            project_path,
            unity_target,
            preview,
            license: license(terms)?,
            license_source,
            archive_members: inventory.remove(&aid).unwrap_or_default(),
        });
    }
    let tags = sqlx::query("SELECT t.name,t.color,t.description,(SELECT json_group_array(alias) FROM (SELECT alias FROM tag_aliases WHERE tag=t.name ORDER BY alias)) AS aliases FROM tags t ORDER BY t.name")
        .fetch_all(&mut *tx).await?.into_iter().map(|r| -> Result<_> {
            Ok(Tag { name:r.get(0), color:r.get(1), description:r.get(2), aliases:serde_json::from_str(r.get(3))? })
        }).collect::<Result<_>>()?;
    let manifest = Manifest {
        format:FORMAT.into(), version:1, package_id:UuidText(id.into()), collections, assets, covers, tags,
        files:sources.iter().map(|(entry,s)| Original { id:s.id,entry:entry.clone(),size:s.size,checksum:s.checksum.clone() }).collect(), asset_files:roles,
        memberships:sqlx::query_as("SELECT m.collection_id,m.asset_id FROM collection_members m JOIN active_assets a ON a.id=m.asset_id JOIN active_collections c ON c.id=m.collection_id ORDER BY 1,2").fetch_all(&mut *tx).await?,
        asset_tags:sqlx::query_as("SELECT t.asset_id, tags.name, t.origin FROM asset_tags t JOIN active_assets a ON a.id=t.asset_id JOIN tags ON tags.name=t.tag ORDER BY 1,2,3").fetch_all(&mut *tx).await?,
        collection_tags:sqlx::query_as("SELECT t.collection_id,tags.name FROM collection_tags t JOIN active_collections c ON c.id=t.collection_id JOIN tags ON tags.name=t.tag ORDER BY 1,2").fetch_all(&mut *tx).await?,
        relations:sqlx::query_as("SELECT r.source_id,r.target_id,r.kind,r.origin FROM relations r JOIN active_assets a ON a.id=r.source_id JOIN active_assets b ON b.id=r.target_id ORDER BY 1,2,3,4").fetch_all(&mut *tx).await?,
    };
    let runtime = Handle::current();
    tokio::task::spawn_blocking(move || -> Result<u64> {
        manifest.verify()?;
        let bytes = serde_json::to_vec(&manifest)?;
        ensure!(
            bytes.len() as u64 <= MAX_MANIFEST,
            "Catalog share manifest exceeds 64 MiB"
        );
        let mut archive = ZipWriter::new(File::create(&destination)?);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        archive.start_file(MANIFEST, options)?;
        archive.write_all(&bytes)?;
        let total = (manifest.covers.len() + sources.len()) as u64;
        let mut done = 0;
        progress(0, total);
        for c in manifest.covers {
            let bytes: Vec<u8> = runtime.block_on(
                sqlx::query_scalar("SELECT image FROM collection_covers WHERE id=?")
                    .bind(c.id)
                    .fetch_one(&mut *tx),
            )?;
            archive.start_file(c.entry, options)?;
            archive.write_all(&bytes)?;
            done += 1;
            progress(done, total);
        }
        runtime.block_on(tx.commit())?;
        let completed = Mutex::new(move || {
            done += 1;
            progress(done, total);
        });
        let scratch = destination
            .parent()
            .context("No directory for ZIP export")?;
        write_originals(&mut archive, options, sources, scratch, || {
            completed.lock().unwrap()();
        })?;
        let file = archive.finish()?;
        file.sync_all()?;
        Ok(file.metadata()?.len())
    })
    .await?
}

fn write_originals(
    archive: &mut ZipWriter<File>,
    options: SimpleFileOptions,
    sources: BTreeMap<String, Source>,
    scratch: &Path,
    completed: impl Fn() + Sync,
) -> Result<()> {
    const MIN_PARALLEL_BYTES: u64 = 4 * 1024 * 1024;
    const MAX_WORKERS: usize = 4;
    type Original = (String, Source);

    let options = options.large_file(true);
    let write = |archive: &mut ZipWriter<File>, originals: Vec<Original>| -> Result<()> {
        for (entry, source) in originals {
            archive.start_file(&entry, options)?;
            write_original(archive, &entry, &source)?;
            completed();
        }
        Ok(())
    };
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MAX_WORKERS)
        .min(sources.len());
    let bytes = sources
        .values()
        .fold(0u64, |sum, s| sum.saturating_add(s.size));
    if workers < 2 || bytes < MIN_PARALLEL_BYTES {
        return write(archive, sources.into_iter().collect());
    }

    // Spread the larger inputs first. Write one shard directly into the final
    // ZIP, and spool the others to disk instead of holding compressed data in RAM.
    let mut originals: Vec<_> = sources.into_iter().collect();
    originals.sort_by_key(|(_, source)| std::cmp::Reverse(source.size));
    let mut shards = Vec::from_iter((0..workers).map(|_| (0u64, Vec::new())));
    for original in originals {
        let (load, files) = shards
            .iter_mut()
            .min_by_key(|(load, files)| (*load, files.len()))
            .unwrap();
        *load = load.saturating_add(original.1.size);
        files.push(original);
    }
    let mut shards = shards.into_iter().map(|(_, files)| files);
    let direct = shards.next().expect("at least two shards");
    thread::scope(|scope| {
        let handles: Vec<_> = shards
            .map(|files| {
                scope.spawn(|| {
                    let mut shard = ZipWriter::new(tempfile::tempfile_in(scratch)?);
                    write(&mut shard, files)?;
                    Ok::<_, anyhow::Error>(shard.finish_into_readable()?)
                })
            })
            .collect();
        write(archive, direct)?;
        for handle in handles {
            let shard = handle
                .join()
                .map_err(|_| anyhow::anyhow!("ZIP compression worker stopped"))??;
            archive.merge_archive(shard)?;
        }
        Ok(())
    })
}

fn license(raw: Option<String>) -> Result<Option<License>> {
    raw.map(|s| Ok(serde_json::from_str::<License>(&s)?.normalized(true)?))
        .transpose()
}

fn write_original(out: &mut impl Write, entry: &str, s: &Source) -> Result<()> {
    let actual = s
        .path
        .canonicalize()
        .map_err(|_| MissingFile(entry.into()))?;
    let normalized = PathBuf::from(local_path(&actual));
    ensure!(
        normalized == s.path && (s.single || normalized.starts_with(&s.base)),
        "Registered original moved: {entry}"
    );
    let file = File::open(actual).with_context(|| format!("Cannot open original {entry}"))?;
    ensure!(
        file.metadata()?.is_file(),
        "Original is not a regular file: {entry}"
    );
    let mut input = file.take(s.size + 1);
    let mut buf = vec![0; 128 * 1024];
    let mut digest = blake3::Hasher::new();
    let mut total = 0;
    loop {
        let n = input
            .read(&mut buf)
            .with_context(|| format!("Cannot read original {entry}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if !s.checksum.is_empty() {
            digest.update(&buf[..n]);
        }
        out.write_all(&buf[..n])?;
    }
    ensure!(
        total == s.size
            && (s.checksum.is_empty() || digest.finalize().to_hex().as_str() == s.checksum),
        "Original changed: {entry}; rescan the source"
    );
    Ok(())
}
