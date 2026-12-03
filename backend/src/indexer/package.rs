use super::*;
use std::collections::HashMap;

impl Indexer {
    /// Index all listed files in one pass. Keep their manifest order for per-member tags.
    pub async fn index_package(
        &self,
        base: &Path,
        identity: &Path,
        name: &str,
        paths: &[PathBuf],
        managed_snapshot: bool,
    ) -> Result<IndexedPath> {
        let _guard = self.pause_scanning().await?;
        self.require_no_pending_purge().await?;
        let relative = paths
            .iter()
            .map(|p| {
                let relative = p
                    .strip_prefix(base)?
                    .to_str()
                    .context("Non-UTF-8 package path")?;
                Ok(relative.replace(std::path::MAIN_SEPARATOR, "/"))
            })
            .collect::<Result<Vec<_>>>()?;
        let key = format!("package:{}", local_path(identity));
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let id: String = sqlx::query_scalar("INSERT INTO scan_roots(id,path,name,recursive) VALUES(?,?,?,0) ON CONFLICT(path) DO UPDATE SET path=excluded.path RETURNING id")
            .bind(Uuid::new_v4().to_string()).bind(key).bind(name).fetch_one(&mut *tx).await?;
        sqlx::query(
            "INSERT OR IGNORE INTO package_sources(root_id,directory,files) VALUES(?,?,'[]')",
        )
        .bind(&id)
        .bind(local_path(base))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let n = sqlx::query("UPDATE package_sources SET files=? WHERE root_id=? AND directory=?")
            .bind(serde_json::to_string(&relative)?)
            .bind(&id)
            .bind(local_path(base))
            .execute(&mut *tx)
            .await?
            .rows_affected();
        ensure!(n == 1, "Package source changed; check its directory");
        if managed_snapshot {
            // Only the private ZIP snapshot provides unambiguous legacy provenance. Never
            // remove independently configured roots from a user's ordinary asset directories.
            for (path, rel) in paths.iter().zip(&relative) {
                let old: Option<String> =
                    sqlx::query_scalar("SELECT id FROM scan_roots WHERE single_file=1 AND path=?")
                        .bind(local_path(path))
                        .fetch_optional(&mut *tx)
                        .await?;
                if let Some(old) = old {
                    sqlx::query("INSERT OR IGNORE INTO asset_files SELECT asset_id,?,?,role,size_bytes,modified_at,checksum,missing FROM asset_files WHERE root_id=?").bind(&id).bind(rel).bind(&old).execute(&mut *tx).await?;
                    sqlx::query("UPDATE assets SET metadata=json_set(metadata,'$.root_id',?) WHERE id IN (SELECT asset_id FROM asset_files WHERE root_id=?) AND json_extract(metadata,'$.root_id')=?").bind(&id).bind(&old).bind(&old).execute(&mut *tx).await?;
                    let busy: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM scan_jobs WHERE root_id=? AND status IN ('queued','running'))").bind(&old).fetch_one(&mut *tx).await?;
                    ensure!(
                        !busy,
                        "A legacy scan is running; retry the package import after it completes"
                    );
                    sqlx::query("UPDATE scan_jobs SET root_id=? WHERE root_id=?")
                        .bind(&id)
                        .bind(&old)
                        .execute(&mut *tx)
                        .await?;
                    sqlx::query("DELETE FROM scan_roots WHERE id=?")
                        .bind(old)
                        .execute(&mut *tx)
                        .await?;
                }
            }
        }
        tx.commit().await?;
        let stats = self.run_scan(&id, None, true).await?;
        ensure!(
            stats.errors.is_empty(),
            "Package scan: {}",
            stats.errors.join("; ")
        );
        let members: HashMap<String,i64> = sqlx::query_as("SELECT relative_path,asset_id FROM asset_files WHERE root_id=? AND role='primary' AND missing=0 AND asset_id IN (SELECT id FROM active_assets)").bind(&id).fetch_all(self.pool()).await?.into_iter().collect();
        let ids = relative
            .iter()
            .map(|rel| {
                members
                    .get(rel)
                    .copied()
                    .with_context(|| format!("File not indexed: {rel}"))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(IndexedPath {
            root_id: id,
            ids,
            imported: stats.added,
            updated: stats.updated,
            skipped: stats.skipped,
            errors: stats.errors,
        })
    }
}
