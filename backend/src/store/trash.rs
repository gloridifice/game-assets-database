use super::*;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrashSelection {
    pub assets: Vec<i64>,
    pub collections: Vec<i64>,
}

impl TrashSelection {
    pub fn normalized(mut self) -> Result<Self> {
        self.assets.sort_unstable();
        self.assets.dedup();
        self.collections.sort_unstable();
        self.collections.dedup();
        if self.assets.is_empty() && self.collections.is_empty() {
            return Err(Error::Invalid(
                "Select at least one asset or collection".into(),
            ));
        }
        Ok(self)
    }

    pub fn asset_ids(&self) -> String {
        json!(self.assets).to_string()
    }
    pub fn collection_ids(&self) -> String {
        json!(self.collections).to_string()
    }

    pub async fn require_trashed(&self, db: &mut SqliteConnection) -> Result<()> {
        self.require_state(db, true).await
    }

    async fn require_state(&self, db: &mut SqliteConnection, trashed: bool) -> Result<()> {
        let count: i64 = if trashed {
            sqlx::query_scalar("SELECT (SELECT count(*) FROM asset_trash WHERE asset_id IN (SELECT value FROM json_each(?))) + (SELECT count(*) FROM collection_trash WHERE collection_id IN (SELECT value FROM json_each(?)))")
        } else {
            sqlx::query_scalar("SELECT (SELECT count(*) FROM active_assets WHERE id IN (SELECT value FROM json_each(?))) + (SELECT count(*) FROM active_collections WHERE id IN (SELECT value FROM json_each(?)))")
        }.bind(self.asset_ids()).bind(self.collection_ids()).fetch_one(db).await?;
        if count as usize != self.assets.len() + self.collections.len() {
            return Err(Error::NotFound);
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct TrashItem {
    kind: &'static str,
    id: i64,
    name: String,
    moved_at: String,
    cause: Option<i64>,
}

impl Store {
    pub async fn trash(&self) -> Result<Vec<TrashItem>> {
        let rows = sqlx::query("SELECT 'asset' AS kind,a.id,a.name,t.moved_at,t.cause FROM asset_trash t JOIN assets a ON a.id=t.asset_id
            UNION ALL SELECT 'collection',c.id,c.name,t.moved_at,NULL FROM collection_trash t JOIN collections c ON c.id=t.collection_id
            ORDER BY moved_at DESC,kind,id DESC").fetch_all(&self.pool).await?;
        rows.into_iter()
            .map(|row| {
                Ok(TrashItem {
                    kind: if row.try_get::<&str, _>("kind")? == "asset" {
                        "asset"
                    } else {
                        "collection"
                    },
                    id: row.try_get("id")?,
                    name: row.try_get("name")?,
                    moved_at: row.try_get("moved_at")?,
                    cause: row.try_get("cause")?,
                })
            })
            .collect()
    }

    pub async fn move_to_trash(&self, selection: TrashSelection) -> Result<()> {
        let selection = selection.normalized()?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        selection.require_state(&mut tx, false).await?;
        // Explicit picks take precedence. Memberships themselves never change here, so all
        // collections (even other picks and already hidden collections) count toward exclusivity.
        sqlx::query("INSERT INTO asset_trash(asset_id) SELECT value FROM json_each(?)")
            .bind(selection.asset_ids())
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO asset_trash(asset_id,cause)
            SELECT m.asset_id,m.collection_id FROM collection_members m JOIN active_assets a ON a.id=m.asset_id
            WHERE m.collection_id IN (SELECT value FROM json_each(?))
            AND NOT EXISTS(SELECT 1 FROM collection_members other WHERE other.asset_id=m.asset_id AND other.collection_id<>m.collection_id)")
            .bind(selection.collection_ids()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO collection_trash(collection_id) SELECT value FROM json_each(?)")
            .bind(selection.collection_ids())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn restore_trash(&self, selection: TrashSelection) -> Result<()> {
        let selection = selection.normalized()?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        selection.require_trashed(&mut tx).await?;
        let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM purge_journal j WHERE
            EXISTS(SELECT 1 FROM json_each(j.selection,'$.collections') p WHERE p.value IN (SELECT value FROM json_each(?1))) OR
            EXISTS(SELECT 1 FROM json_each(j.selection,'$.assets') p JOIN asset_trash t ON t.asset_id=p.value
              WHERE t.asset_id IN (SELECT value FROM json_each(?2)) OR t.cause IN (SELECT value FROM json_each(?1))))")
            .bind(selection.collection_ids()).bind(selection.asset_ids()).fetch_one(&mut *tx).await?;
        if pending {
            return Err(Error::Conflict(
                "Finish the pending permanent deletion before restoring these records".into(),
            ));
        }
        sqlx::query("DELETE FROM asset_trash WHERE asset_id IN (SELECT value FROM json_each(?)) OR cause IN (SELECT value FROM json_each(?))")
            .bind(selection.asset_ids()).bind(selection.collection_ids()).execute(&mut *tx).await?;
        sqlx::query(
            "DELETE FROM collection_trash WHERE collection_id IN (SELECT value FROM json_each(?))",
        )
        .bind(selection.collection_ids())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
