use super::*;
use sqlx::Sqlite;
use sqlx::pool::PoolConnection;

impl Store {
    pub async fn backup(&self, path: &Path) -> Result<()> {
        let filename = path
            .to_str()
            .ok_or_else(|| Error::Invalid("Invalid backup path".into()))?;
        sqlx::query("VACUUM INTO ?")
            .bind(filename)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn restore(&self, path: &Path) -> Result<()> {
        if !path.is_file() {
            return Err(Error::NotFound);
        }
        let filename = path
            .to_str()
            .ok_or_else(|| Error::Invalid("Invalid backup path".into()))?;
        // A dedicated connection ensures that an attachment never returns to the pool.
        let connection = self.pool.acquire().await?;
        let mut db = PoolConnection::<Sqlite>::detach(connection);
        sqlx::query("ATTACH DATABASE ? AS snapshot")
            .bind(filename)
            .execute(&mut db)
            .await?;
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM pragma_table_list
            WHERE schema='main' AND type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name",
        )
        .fetch_all(&mut db)
        .await?;
        let snapshot: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM pragma_table_list
            WHERE schema='snapshot' AND type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name",
        )
        .fetch_all(&mut db)
        .await?;
        // An old backup contains name-based memberships instead of the four collection tables.
        let legacy = snapshot.iter().any(|t| t == "asset_collections");
        let mut expected = tables.clone();
        // These additive features may be missing even in a backup with the same version.
        for optional in [
            "package_sources",
            "model_glb_derivatives",
            "share_jobs",
            "share_receipts",
        ] {
            if !snapshot.iter().any(|t| t == optional) {
                expected.retain(|t| t != optional);
            }
        }
        let version: i64 = sqlx::query_scalar("PRAGMA snapshot.user_version")
            .fetch_one(&mut db)
            .await?;
        if version < 4 {
            expected.retain(|t| {
                !matches!(
                    t.as_str(),
                    "asset_trash" | "collection_trash" | "index_exclusions" | "purge_journal"
                )
            });
        }
        if version < 3 {
            expected.retain(|t| {
                !matches!(
                    t.as_str(),
                    "asset_licenses" | "collection_licenses" | "license_sources"
                )
            });
        }
        if legacy {
            expected.retain(|t| {
                !matches!(
                    t.as_str(),
                    "collections" | "collection_members" | "collection_tags" | "collection_covers"
                )
            });
            // Early v1 catalogs also predate the derived package-entry index.
            if !snapshot.iter().any(|t| t == "archive_members") {
                expected.retain(|t| t != "archive_members");
            }
            expected.push("asset_collections".into());
            expected.sort();
        }
        if expected != snapshot || !snapshot.iter().any(|name| name == "assets") {
            return Err(Error::Invalid(
                "Backup schema does not match this catalog version".into(),
            ));
        }
        let integrity: String = sqlx::query_scalar("PRAGMA snapshot.quick_check")
            .fetch_one(&mut db)
            .await?;
        if integrity != "ok" {
            return Err(Error::Invalid(format!(
                "Invalid SQLite backup: {integrity}"
            )));
        }
        // Disable cascading deletes while replacing the complete graph, verify before commit.
        sqlx::query("PRAGMA foreign_keys=OFF")
            .execute(&mut db)
            .await?;
        use sqlx::Connection;
        let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
        let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM main.purge_journal)")
            .fetch_one(&mut *tx)
            .await?;
        if pending {
            return Err(Error::Conflict(
                "Finish the pending permanent deletion before restoring a database backup".into(),
            ));
        }
        // Clear assets before trash markers so the restore trigger cannot repopulate FTS with old rows.
        sqlx::query("DELETE FROM main.assets")
            .execute(&mut *tx)
            .await?;
        for name in &tables {
            let ident = quote_identifier(name);
            sqlx::query(AssertSqlSafe(format!("DELETE FROM main.{ident}")))
                .execute(&mut *tx)
                .await?;
        }
        // Asset tags must be copied after their parent rows to keep the FTS triggers in sync.
        let mut order = tables;
        order.sort_by_key(|name| match name.as_str() {
            "assets" => 0,
            "asset_tags" => 2,
            "asset_trash" => 3,
            _ => 1,
        });
        for name in &order {
            if name == "share_jobs" || !snapshot.contains(name) {
                continue;
            }
            let ident = quote_identifier(name);
            sqlx::query(AssertSqlSafe(format!(
                "INSERT INTO main.{ident} SELECT * FROM snapshot.{ident}"
            )))
            .execute(&mut *tx)
            .await?;
        }
        if legacy {
            collections::import_legacy_members(&mut tx, "snapshot").await?;
        }
        let broken = sqlx::query("PRAGMA main.foreign_key_check")
            .fetch_optional(&mut *tx)
            .await?;
        if broken.is_some() {
            return Err(Error::Invalid(
                "Backup contains invalid record references".into(),
            ));
        }
        sqlx::query(r#"UPDATE scan_jobs SET status='failed',finished=unixepoch(),errors='["Restored from backup"]' WHERE status IN ('queued','running')"#)
            .execute(&mut *tx).await?;
        sqlx::query(
            "UPDATE scan_roots SET status='idle',signature='' WHERE status IN ('queued','running')",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

fn quote_identifier(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}
