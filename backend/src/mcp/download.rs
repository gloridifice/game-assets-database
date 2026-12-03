use super::*;
use crate::model_glb::ModelFormat;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
};
use uuid::Uuid;

const DEFAULT_CHUNK: usize = 12 * 1024;
pub(super) const MAX_CHUNK: usize = 192 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    collection_id: Option<i64>,
    asset_id: Option<i64>,
    cursor: Option<String>,
    chunk_bytes: Option<usize>,
    #[serde(default)]
    model_format: ModelFormat,
}

/// One anonymous temporary file per stdio connection, never a path supplied by a client.
#[derive(Default)]
pub(super) struct Downloads(Option<Snapshot>, Option<PathBuf>);
struct Snapshot {
    id: i64,
    asset: bool,
    format: ModelFormat,
    token: Uuid,
    asset_ids: Vec<i64>,
    zip: File,
    size: u64,
}
impl Downloads {
    pub(super) fn new(data: &Path) -> Self {
        Self(None, Some(data.to_owned()))
    }

    pub(super) fn data(&self) -> Option<&Path> {
        self.1.as_deref()
    }

    pub(super) async fn chunk(
        &mut self,
        store: &Store,
        args: &Value,
        asset: bool,
    ) -> Result<Value> {
        let req: Request = serde_json::from_value(args.clone())?;
        let id = match (asset, req.asset_id, req.collection_id) {
            (true, Some(id), None) | (false, None, Some(id)) if id > 0 => id,
            _ => bail!("Invalid download ID"),
        };
        let len = req.chunk_bytes.unwrap_or(DEFAULT_CHUNK);
        ensure!(
            (1..=MAX_CHUNK).contains(&len),
            "chunk_bytes must be between 1 and {MAX_CHUNK}"
        );
        let (snap, offset) = if let Some(cursor) = req.cursor {
            let (token, offset) = cursor.split_once('/').context("Invalid download cursor")?;
            let token = Uuid::parse_str(token).context("Invalid download cursor")?;
            let snap = self
                .0
                .as_mut()
                .filter(|s| s.token == token && s.id == id && s.asset == asset)
                .context("No matching download in this session; restart without cursor")?;
            ensure!(
                snap.format == req.model_format,
                "model_format differs from the cursor snapshot"
            );
            store
                .require_active_download((!asset).then_some(id), &snap.asset_ids)
                .await
                .context(
                    "Download contains records that are no longer active; restart without cursor",
                )?;
            let offset: u64 = offset.parse().context("Invalid download offset")?;
            ensure!(offset < snap.size, "Download offset outside ZIP");
            (snap, offset)
        } else {
            let f = if req.model_format == ModelFormat::Glb {
                crate::imports::download_model_zip(
                    store,
                    self.data().context("Catalog storage unavailable")?,
                    id,
                    asset,
                )
                .await?
            } else if asset {
                crate::imports::asset_zip(store, id).await?
            } else {
                crate::imports::download_zip(store, id).await?
            };
            let size = f.file.metadata()?.len();
            (
                self.0.insert(Snapshot {
                    id,
                    asset,
                    format: req.model_format,
                    token: Uuid::new_v4(),
                    size,
                    asset_ids: f.asset_ids,
                    zip: File::from_std(f.file),
                }),
                0,
            )
        };
        let mut buf = vec![0; (snap.size - offset).min(len as u64) as usize];
        snap.zip.seek(io::SeekFrom::Start(offset)).await?;
        snap.zip.read_exact(&mut buf).await?;
        let next = offset + buf.len() as u64;
        Ok(
            json!({(if asset {"asset_id"} else {"collection_id"}):id,"filename":format!("{}-{id}.zip",if asset {"asset"} else {"collection"}),"mime_type":"application/zip","encoding":"base64","offset":offset,"total_bytes":snap.size,"data":STANDARD.encode(buf),"next_cursor":(next<snap.size).then(||format!("{}/{next}",snap.token))}),
        )
    }
}
