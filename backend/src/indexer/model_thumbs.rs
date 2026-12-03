use super::*;
use anyhow::bail;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
};

struct Renderer {
    child: Child,
    output: Lines<BufReader<ChildStdout>>,
}
impl Renderer {
    fn start(script: &Path, bundle: &Path, server: &str) -> Result<Self> {
        let mut child = Command::new("node")
            .arg(script)
            .arg(bundle)
            .arg(server)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        Ok(Self { child, output })
    }
    async fn render(&mut self, id: i64, derivative: bool) -> Result<Vec<u8>> {
        let request = if derivative {
            json!({"id": id, "derivative": true})
        } else {
            json!(id)
        };
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{request}\n").as_bytes())
            .await?;
        let reply = self
            .output
            .next_line()
            .await?
            .context("Model renderer stopped; check Chrome and Playwright installation")?;
        let reply: Value = serde_json::from_str(&reply)?;
        if let Some(e) = reply["error"].as_str() {
            bail!("{e}")
        }
        let bytes = STANDARD.decode(reply["image"].as_str().context("Missing image")?)?;
        ensure!(
            bytes.len() < 1024 * 1024
                && bytes.starts_with(b"RIFF")
                && bytes.get(8..12) == Some(b"WEBP"),
            "Invalid thumbnail"
        );
        Ok(bytes)
    }
}

const READY_GLB_CHECKSUM: &str = "SELECT checksum FROM model_glb_derivatives WHERE asset_id=? AND state='ready' AND checksum IS NOT NULL";

fn derivative_revision(checksum: &str) -> String {
    blake3::hash(format!("v1:glb-derivative:{checksum}").as_bytes())
        .to_hex()
        .to_string()
}

impl Indexer {
    fn model_image(&self, id: i64, revision: &str) -> Result<PathBuf> {
        ensure!(
            revision.len() == 64 && revision.bytes().all(|c| c.is_ascii_hexdigit()),
            "Invalid thumbnail revision"
        );
        Ok(self
            .data_dir
            .join("thumbnails")
            .join(format!("model-{id}-{revision}.webp")))
    }
    pub(super) async fn cached_model_thumbnail(
        &self,
        id: i64,
        format: &str,
    ) -> Result<Option<PathBuf>> {
        let rev: Option<String> = sqlx::query_scalar(
            "SELECT revision FROM model_thumbnails WHERE asset_id=? AND status='ready'",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        if let Some(rev) = rev {
            if !matches!(format, "glb" | "gltf") {
                let checksum: Option<String> = sqlx::query_scalar(READY_GLB_CHECKSUM)
                    .bind(id)
                    .fetch_optional(self.pool())
                    .await?;
                if !checksum.is_some_and(|checksum| derivative_revision(&checksum) == rev) {
                    return Ok(None);
                }
            }
            let path = self.model_image(id, &rev)?;
            if path.is_file() {
                return Ok(Some(path));
            }
            // Evicted images are regenerated on demand, not in a continuous eviction loop.
            let mut tx = self.pool().begin().await?;
            let changed = sqlx::query(
                "UPDATE model_thumbnails SET status='pending' WHERE asset_id=? AND revision=? AND status='ready'",
            )
            .bind(id)
            .bind(rev)
            .execute(&mut *tx)
            .await?;
            if changed.rows_affected() > 0 {
                sqlx::query("UPDATE assets SET preview_url=NULL, metadata=json_set(metadata,'$.model_thumbnail','pending') WHERE id=?").bind(id).execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        Ok(None)
    }
    pub fn start_model_thumbnails(self, script: PathBuf, bundle: PathBuf, server: String) {
        tokio::spawn(async move {
            if !script.is_file() || !bundle.is_file() {
                eprintln!("Model thumbnails disabled: missing renderer script or frontend bundle");
                return;
            }
            let mut renderer = None;
            loop {
                if let Err(e) = self
                    .model_pass(&script, &bundle, &server, &mut renderer)
                    .await
                {
                    eprintln!("Model thumbnail worker: {e:#}")
                }
                // Release the browser once the batch is complete.
                drop(renderer.take());
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
    }
    async fn model_pass(
        &self,
        script: &Path,
        bundle: &Path,
        server: &str,
        renderer: &mut Option<Renderer>,
    ) -> Result<()> {
        let rows = sqlx::query("SELECT a.id,a.path,a.preview_url,t.revision,t.status,t.attempted,
            a.format IN ('glb','gltf') AS native,d.checksum AS glb_checksum,
            group_concat(json_array(f.relative_path,f.role,f.checksum,f.size_bytes,f.modified_at,f.missing) ORDER BY f.relative_path,f.role) AS files
            FROM active_assets a JOIN asset_files f ON f.asset_id=a.id LEFT JOIN model_thumbnails t ON t.asset_id=a.id
            LEFT JOIN model_glb_derivatives d ON d.asset_id=a.id AND d.state='ready'
            WHERE a.kind='model' AND json_extract(a.metadata,'$.status')='available'
              AND (a.format IN ('glb','gltf') OR d.checksum IS NOT NULL OR t.asset_id IS NOT NULL)
            GROUP BY a.id ORDER BY a.id").fetch_all(self.pool()).await?;
        for r in rows {
            let id: i64 = r.get("id");
            let url: Option<String> = r.get("preview_url");
            let base = format!("/api/assets/{id}/thumbnail");
            if url
                .as_deref()
                .is_some_and(|u| u != base && !u.starts_with(&format!("{base}?v=")))
            {
                continue; // Preserve a curator-supplied preview URL.
            }
            if super::scan::sidecar(Path::new(r.get::<&str, _>("path"))).is_file() {
                if url.as_deref() != Some(&base) {
                    sqlx::query("UPDATE assets SET preview_url=? WHERE id=?")
                        .bind(base)
                        .bind(id)
                        .execute(self.pool())
                        .await?;
                }
                continue;
            }
            let native = r.get::<bool, _>("native");
            let checksum: Option<String> = r.get("glb_checksum");
            let rev = if native {
                blake3::hash(format!("v1:{}", r.get::<String, _>("files")).as_bytes())
                    .to_hex()
                    .to_string()
            } else if let Some(checksum) = &checksum {
                derivative_revision(checksum)
            } else {
                // The old generated image must not be used while its GLB is being replaced.
                if let Some(url) = url.filter(|u| u.starts_with(&format!("{base}?v="))) {
                    sqlx::query("UPDATE assets SET preview_url=NULL,metadata=json_remove(metadata,'$.model_thumbnail')
                        WHERE id=? AND preview_url=? AND NOT EXISTS(SELECT 1 FROM model_glb_derivatives WHERE asset_id=? AND state='ready' AND checksum IS NOT NULL)")
                        .bind(id).bind(url).bind(id).execute(self.pool()).await?;
                }
                continue;
            };
            let same = r.get::<Option<String>, _>("revision").as_deref() == Some(&rev);
            let status = r.get::<Option<String>, _>("status");
            let versioned = format!("{base}?v={rev}");
            if same && status.as_deref() == Some("ready") {
                if !url.as_deref().is_some_and(|u| u.starts_with(&versioned)) {
                    sqlx::query("UPDATE assets SET preview_url=? WHERE id=?")
                        .bind(&versioned)
                        .bind(id)
                        .execute(self.pool())
                        .await?;
                }
                continue;
            }
            if same
                && status.as_deref() == Some("failed")
                && now() - r.get::<i64, _>("attempted") < 3600
            {
                continue;
            }
            sqlx::query("INSERT INTO model_thumbnails(asset_id,revision,status,attempted) VALUES(?,?,'pending',?) ON CONFLICT(asset_id) DO UPDATE SET revision=excluded.revision,status='pending',attempted=excluded.attempted,error=NULL").bind(id).bind(&rev).bind(now()).execute(self.pool()).await?;
            let result = async {
                if renderer.is_none() {
                    *renderer = Some(Renderer::start(script, bundle, server)?);
                }
                let bytes = tokio::time::timeout(
                    Duration::from_secs(30),
                    renderer.as_mut().unwrap().render(id, !native),
                )
                .await??;
                let _guard = self.pause_scanning().await?;
                self.store.require_active_asset(id).await?;
                let target = self.model_image(id, &rev)?;
                let dir = target.parent().unwrap();
                std::fs::create_dir_all(dir)?;
                let mut temp = tempfile::NamedTempFile::new_in(dir)?;
                std::io::Write::write_all(&mut temp, &bytes)?;
                temp.persist(&target)?;
                let mb: Option<String> =
                    sqlx::query_scalar("SELECT value FROM app_settings WHERE key='cacheLimitMb'")
                        .fetch_optional(self.pool())
                        .await?;
                let mut usage = self.cache_bytes.lock().unwrap();
                *usage = Some(super::view::trim_cache(
                    dir,
                    &target,
                    mb.and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(512)
                        .max(1)
                        .saturating_mul(1024 * 1024),
                )?);
                Ok::<_, anyhow::Error>(())
            }
            .await;
            let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
            if !native {
                let current: Option<String> = sqlx::query_scalar(READY_GLB_CHECKSUM)
                    .bind(id)
                    .fetch_optional(&mut *tx)
                    .await?;
                if current != checksum {
                    continue;
                }
            }
            let (status, error, url) = match result {
                Ok(()) => ("ready", None, Some(format!("{versioned}&t={}", now()))),
                Err(e) => {
                    drop(renderer.take());
                    eprintln!("Model thumbnail #{id}: {e:#}");
                    ("failed", Some(format!("{e:#}")), None)
                }
            };
            sqlx::query(
                "UPDATE model_thumbnails SET status=?,error=? WHERE asset_id=? AND revision=?",
            )
            .bind(status)
            .bind(error)
            .bind(id)
            .bind(&rev)
            .execute(&mut *tx)
            .await?;
            sqlx::query("UPDATE assets SET preview_url=?,metadata=json_set(metadata,'$.model_thumbnail',?) WHERE id=?").bind(url).bind(status).bind(id).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        Ok(())
    }
}
