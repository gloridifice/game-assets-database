//! Import orchestration shared by stdio and HTTP. Scans commit independently; the
//! collection, memberships, manual tags and validated cover copies commit together.
mod package;
pub use package::{MAX_ZIP_BYTES, import_package};
pub(crate) use package::{asset_zip, download_model_zip, download_zip, relative as portable_path};

use crate::{
    AppState,
    cover::Cover,
    indexer::{Indexer, ordinary_source},
    store::{CollectionTarget, ImportMembers, License, Store},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const MAX_MEMBERS: usize = 1024;
const MAX_COVERS: usize = 16;
const MAX_COVER_BYTES: usize = 32 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Source {
    File { path: PathBuf },
    Asset { asset_id: i64 },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InlineCollection {
    license: Option<License>,
    name: Option<String>,
    collection_id: Option<i64>,
    #[serde(default)]
    collection_tags: Vec<String>,
    #[serde(default)]
    members: Vec<Source>,
    #[serde(default)]
    covers: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetInput {
    license: Option<License>,
    path: PathBuf,
    #[serde(default)]
    tags: Vec<String>,
    collection: Option<String>,
    collection_id: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageInput {
    pub path: PathBuf,
    pub manifest: Option<String>,
}

struct Plan {
    license: Option<License>,
    target: CollectionTarget,
    tags: Vec<String>,
    members: Members,
    covers: Vec<Cover>,
}

struct MemberTerms {
    tags: Vec<String>,
    license: Option<License>,
}
enum Members {
    Inline(Vec<(Source, Vec<String>)>),
    Package {
        base: PathBuf,
        identity: PathBuf,
        snapshot: bool,
        entries: Vec<(PathBuf, MemberTerms)>,
    },
}

fn validate_tags(tags: &[String]) -> Result<()> {
    ensure!(tags.len() <= 128, "Too many tags (maximum 128)");
    ensure!(
        tags.iter().all(|v| !v.trim().is_empty() && v.len() <= 512),
        "Tags must be nonempty and at most 512 bytes"
    );
    Ok(())
}

fn name_target(name: String) -> Result<CollectionTarget> {
    ensure!(
        !name.trim().is_empty() && name.len() <= 512,
        "Collection name must be nonempty and at most 512 bytes"
    );
    Ok(CollectionTarget::Name(name))
}

async fn target(store: &Store, name: Option<String>, id: Option<i64>) -> Result<CollectionTarget> {
    match (name, id) {
        (Some(name), None) => name_target(name),
        (None, Some(id)) if id > 0 => {
            store
                .collection(id)
                .await
                .context("Unknown collection_id")?;
            Ok(CollectionTarget::Id(id))
        }
        _ => bail!("Specify a collection name or a positive collection_id, not both"),
    }
}

async fn apply(state: &AppState, plan: Plan) -> Result<Value> {
    let mut members = Vec::new();
    let (mut imported, mut updated, mut skipped) = (0, 0, 0);
    match plan.members {
        Members::Package {
            base,
            identity,
            snapshot,
            entries,
        } if !entries.is_empty() => {
            let CollectionTarget::Name(name) = &plan.target else {
                bail!("A package requires a name")
            };
            let (paths, terms): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
            let r = state
                .indexer
                .index_package(&base, &identity, name, &paths, snapshot)
                .await?;
            (imported, updated, skipped) = (r.imported, r.updated, r.skipped);
            members.extend(r.ids.into_iter().zip(terms).map(
                |(id, MemberTerms { tags, license })| ImportMembers {
                    ids: vec![id],
                    license,
                    from_files: true,
                    tags,
                },
            ));
        }
        Members::Package { .. } => (),
        Members::Inline(sources) => {
            for (source, tags) in sources {
                let from_files = matches!(source, Source::File { .. });
                let ids = match source {
                    Source::Asset { asset_id } => vec![asset_id],
                    Source::File { path } => {
                        let r = state
                            .indexer
                            .index_path(&path, &[])
                            .await
                            .with_context(|| format!("Scan {}", path.display()))?;
                        ensure!(
                            r.errors.is_empty(),
                            "{}: {} scan errors: {}",
                            path.display(),
                            r.errors.len(),
                            r.errors.first().map(String::as_str).unwrap_or("")
                        );
                        imported += r.imported;
                        updated += r.updated;
                        skipped += r.skipped;
                        r.ids
                    }
                };
                members.push(ImportMembers {
                    ids,
                    tags,
                    license: None,
                    from_files,
                });
            }
        }
    }
    let c = state
        .store
        .merge_collection(
            &plan.target,
            plan.license.as_ref(),
            &plan.tags,
            &members,
            &plan.covers,
        )
        .await?;
    Ok(
        json!({"collection_id":c.id, "collection":c, "imported":imported, "updated":updated, "skipped":skipped}),
    )
}

async fn commit_plan(state: &AppState, plan: Plan) -> Result<Value> {
    apply(state, plan).await.context("Collection changes not applied on failure; already indexed files may remain in the catalog")
}

/// Only constructed for an explicitly write-enabled stdio server. Never starts the watcher.
pub struct McpImports {
    state: AppState,
    roots: Vec<PathBuf>,
}

impl McpImports {
    pub fn configured(store: &Store, data_dir: &Path) -> Result<Option<Self>> {
        let Some(raw) = env::var_os("GAME_DATABASE_MCP_IMPORT_ROOTS").filter(|v| !v.is_empty())
        else {
            return Ok(None);
        };
        let mut roots = Vec::new();
        for p in env::split_paths(&raw) {
            ensure!(p.is_absolute(), "Import roots must be absolute directories");
            let p = fs::canonicalize(&p).with_context(|| format!("Import root {}", p.display()))?;
            ensure!(
                p.is_dir() && !p.starts_with(data_dir),
                "Invalid import root: {}",
                p.display()
            );
            roots.push(p);
        }
        ensure!(!roots.is_empty(), "No import roots configured");
        Ok(Some(Self {
            roots,
            state: AppState {
                store: store.clone(),
                indexer: Indexer::open(store.clone(), data_dir.to_owned())?,
                data_dir: data_dir.to_owned(),
            },
        }))
    }

    fn allowed(&self, path: &Path) -> Result<PathBuf> {
        ensure!(
            path.is_absolute(),
            "Provide an absolute path on the MCP server"
        );
        let path =
            fs::canonicalize(path).with_context(|| format!("Cannot open {}", path.display()))?;
        ensure!(
            self.roots.iter().any(|r| path.starts_with(r))
                && !path.starts_with(&self.state.data_dir),
            "Path outside allowed import roots"
        );
        ensure!(
            path.is_file() || path.is_dir(),
            "Expected a file or directory"
        );
        Ok(path)
    }

    pub async fn asset(&self, input: AssetInput) -> Result<Value> {
        let path = self.allowed(&input.path)?;
        let license = input.license.map(|l| l.normalized(true)).transpose()?;
        validate_tags(&input.tags)?;
        let into = if input.collection.is_some() || input.collection_id.is_some() {
            Some(target(&self.state.store, input.collection, input.collection_id).await?)
        } else {
            None
        };
        let tags = if into.is_some() { &[][..] } else { &input.tags };
        let r = self.state.indexer.index_path(&path, tags).await?;
        let mut response = json!({"root_id":r.root_id,"imported":r.imported,"updated":r.updated,"skipped":r.skipped,
            "total":r.ids.len(),"errors":r.errors,"asset_ids":r.ids.iter().take(20).collect::<Vec<_>>()});
        if let Some(target) = into {
            let group = ImportMembers {
                ids: r.ids,
                tags: input.tags,
                license,
                from_files: true,
            };
            let c = self
                .state
                .store
                .merge_collection(&target, None, &[], &[group], &[])
                .await
                .context("Files indexed, collection changes not applied")?;
            response["collection_id"] = json!(c.id);
        } else if let Some(l) = license {
            self.state.store.import_asset_license(&r.ids, &l).await?;
        }
        Ok(response)
    }

    pub async fn collection(&self, input: InlineCollection) -> Result<Value> {
        let license = input.license.map(|l| l.normalized(true)).transpose()?;
        let target = target(&self.state.store, input.name, input.collection_id).await?;
        validate_tags(&input.collection_tags)?;
        ensure!(
            input.members.len() <= MAX_MEMBERS && input.covers.len() <= MAX_COVERS,
            "Too many members or covers"
        );
        let mut members = Vec::new();
        for source in input.members {
            let source = match source {
                Source::File { path } => {
                    let path = self.allowed(&path)?;
                    ordinary_source(&path)?;
                    Source::File { path }
                }
                Source::Asset { asset_id } => {
                    self.state
                        .store
                        .get(asset_id)
                        .await
                        .context("Unknown member asset_id")?;
                    Source::Asset { asset_id }
                }
            };
            members.push((source, vec![]));
        }
        let mut covers = Vec::new();
        let mut bytes = 0;
        for source in input.covers {
            let path = match source {
                Source::File { path } => path,
                Source::Asset { asset_id } => self.state.indexer.file_path(asset_id, None).await?,
            };
            let path = self.allowed(&path)?;
            ensure!(path.is_file(), "Cover must be a file");
            let cover = tokio::task::spawn_blocking(move || read_cover(&path)).await??;
            push_cover(&mut covers, &mut bytes, cover)?;
        }
        commit_plan(
            &self.state,
            Plan {
                target,
                tags: input.collection_tags,
                license,
                members: Members::Inline(members),
                covers,
            },
        )
        .await
    }

    pub async fn package(&self, input: PackageInput) -> Result<Value> {
        import_package(&self.state, self.allowed(&input.path)?, input.manifest).await
    }
}

fn read_cover(path: &Path) -> Result<Cover> {
    let name = path
        .file_name()
        .context("Missing cover name")?
        .to_string_lossy()
        .into_owned();
    Cover::read(name, fs::File::open(path)?).with_context(|| format!("Cover {}", path.display()))
}

fn push_cover(covers: &mut Vec<Cover>, bytes: &mut usize, cover: Cover) -> Result<()> {
    *bytes += cover.bytes.len();
    ensure!(
        *bytes <= MAX_COVER_BYTES,
        "Combined cover size exceeds 32 MiB"
    );
    covers.push(cover);
    Ok(())
}
