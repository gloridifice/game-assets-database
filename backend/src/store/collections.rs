use super::*;

pub(super) async fn import_legacy_members(
    db: &mut SqliteConnection,
    schema: &'static str,
) -> Result<()> {
    // The source is either the open catalog or an attached v1 backup. Never modify the backup.
    sqlx::raw_sql(AssertSqlSafe(format!("INSERT OR IGNORE INTO main.collections(name)
        SELECT min(name COLLATE BINARY) FROM {schema}.asset_collections GROUP BY name COLLATE NOCASE;
        INSERT OR IGNORE INTO main.collection_members(collection_id,asset_id)
        SELECT c.id,m.asset_id FROM {schema}.asset_collections m JOIN main.collections c ON c.name=m.name;")))
        .execute(db).await?;
    Ok(())
}

pub(crate) async fn ensure_collection(db: &mut SqliteConnection, name: &str) -> Result<i64> {
    Ok(sqlx::query_scalar("INSERT INTO collections(name) VALUES(?) ON CONFLICT(name) DO UPDATE SET name=collections.name WHERE collections.id IN (SELECT id FROM active_collections) RETURNING id")
        .bind(required(name, "Collection")?).fetch_one(db).await?)
}

pub enum CollectionTarget {
    Name(String),
    Id(i64),
}

pub struct ImportMembers {
    pub license: Option<License>,
    pub from_files: bool,
    pub ids: Vec<i64>,
    pub tags: Vec<String>,
}

fn summary(row: SqliteRow) -> Result<CollectionSummary> {
    Ok(CollectionSummary {
        license: optional_license(&row)?,
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        count: row.try_get::<i64, _>("count")? as u64,
        tags: decode(&row, "tag_list")?,
        cover_count: row.try_get::<i64, _>("cover_count")? as u64,
        primary_cover_id: row.try_get("primary_cover_id")?,
    })
}

async fn detail(db: &mut SqliteConnection, id: i64) -> Result<CollectionDetail> {
    let summary = summary(
        sqlx::query("SELECT * FROM collection_summary WHERE id=?")
            .bind(id)
            .fetch_one(&mut *db)
            .await?,
    )?;
    let member_types = sqlx::query_as("SELECT a.kind,count(*) FROM collection_members m JOIN active_assets a ON a.id=m.asset_id WHERE m.collection_id=? GROUP BY a.kind")
        .bind(id).fetch_all(&mut *db).await?.into_iter().collect();
    let rows = sqlx::query("SELECT id,name,mime_type FROM collection_covers WHERE collection_id=? ORDER BY position,id")
        .bind(id).fetch_all(db).await?;
    let covers = rows
        .iter()
        .map(|row| {
            Ok(CoverInfo {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                mime_type: row.try_get("mime_type")?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(CollectionDetail {
        summary,
        covers,
        member_types,
    })
}

impl Store {
    pub async fn collections(&self, filter: &CollectionFilter) -> Result<Vec<CollectionSummary>> {
        sqlx::query("SELECT * FROM collection_summary WHERE instr(lower(name),lower(?))>0 AND (? IS NULL OR coalesce(json_extract(license,'$.permission'),'unknown')=?) AND
            (?='' OR id IN (SELECT collection_id FROM collection_tags WHERE tag=coalesce((SELECT tag FROM tag_aliases WHERE alias=?),?))) ORDER BY name,id")
            .bind(filter.q.trim()).bind(filter.permission.map(Permission::key)).bind(filter.permission.map(Permission::key)).bind(filter.tag.trim()).bind(filter.tag.trim()).bind(filter.tag.trim())
            .fetch_all(&self.pool).await?.into_iter().map(summary).collect()
    }

    pub async fn collection(&self, id: i64) -> Result<CollectionDetail> {
        let mut tx = self.pool.begin().await?;
        let record = detail(&mut tx, id).await?;
        tx.commit().await?;
        Ok(record)
    }

    pub async fn save_collection(
        &self,
        id: Option<i64>,
        name: &str,
        tags: &[String],
        license: Option<&License>,
    ) -> Result<CollectionDetail> {
        let name = required(name, "Collection")?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let id = if let Some(id) = id {
            sqlx::query_scalar("UPDATE collections SET name=? WHERE id IN (SELECT id FROM active_collections WHERE id=?) RETURNING id")
                .bind(name)
                .bind(id)
                .fetch_one(&mut *tx)
                .await?
        } else {
            sqlx::query_scalar("INSERT INTO collections(name) VALUES(?) RETURNING id")
                .bind(name)
                .fetch_one(&mut *tx)
                .await?
        };
        sqlx::query("DELETE FROM collection_tags WHERE collection_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for tag in tags {
            let canonical = ensure_tag(&mut tx, tag).await?;
            sqlx::query("INSERT OR IGNORE INTO collection_tags(collection_id,tag) VALUES(?,?)")
                .bind(id)
                .bind(canonical)
                .execute(&mut *tx)
                .await?;
        }
        if let Some(l) = license {
            sqlx::query("INSERT INTO collection_licenses VALUES(?,?) ON CONFLICT(collection_id) DO UPDATE SET license=excluded.license").bind(id).bind(l.encoded(false)?).execute(&mut *tx).await?;
        }
        let record = detail(&mut tx, id).await?;
        tx.commit().await?;
        Ok(record)
    }

    /// Additive imports never replace hand-curated tags, members or the primary cover.
    /// Serialize the cover lookup/append across Web and stdio processes, including retries.
    pub async fn merge_collection(
        &self,
        target: &CollectionTarget,
        license: Option<&License>,
        tags: &[String],
        members: &[ImportMembers],
        covers: &[crate::cover::Cover],
    ) -> Result<CollectionSummary> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let cid = match target {
            CollectionTarget::Name(name) => ensure_collection(&mut tx, name).await?,
            CollectionTarget::Id(id) => {
                sqlx::query_scalar("SELECT id FROM active_collections WHERE id=?")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?
            }
        };
        for tag in tags {
            let tag = ensure_tag(&mut tx, tag).await?;
            sqlx::query("INSERT OR IGNORE INTO collection_tags(collection_id,tag) VALUES(?,?)")
                .bind(cid)
                .bind(tag)
                .execute(&mut *tx)
                .await?;
        }
        if let Some(l) = license {
            sqlx::query("INSERT OR IGNORE INTO collection_licenses VALUES(?,?)")
                .bind(cid)
                .bind(l.encoded(true)?)
                .execute(&mut *tx)
                .await?;
        }
        for group in members {
            let ids = json!(group.ids).to_string();
            let hidden: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM json_each(?) j WHERE j.value NOT IN (SELECT id FROM active_assets))")
                .bind(&ids).fetch_one(&mut *tx).await?;
            if hidden {
                return Err(Error::NotFound);
            }
            sqlx::query("INSERT OR IGNORE INTO collection_members(collection_id,asset_id) SELECT ?,value FROM json_each(?)")
                .bind(cid).bind(&ids).execute(&mut *tx).await?;
            if group.from_files {
                // Apply a manifest override only on first source assignment. A reimport must
                // not undo an operator's decision to switch back to inheritance.
                if let Some(l) = &group.license {
                    sqlx::query("INSERT OR IGNORE INTO asset_licenses SELECT value,? FROM json_each(?) WHERE value NOT IN (SELECT asset_id FROM license_sources)").bind(l.encoded(true)?).bind(&ids).execute(&mut *tx).await?;
                }
                sqlx::query("INSERT OR IGNORE INTO license_sources(asset_id,collection_id) SELECT value,? FROM json_each(?)").bind(cid).bind(&ids).execute(&mut *tx).await?;
            }
            for tag in &group.tags {
                let tag = ensure_tag(&mut tx, tag).await?;
                sqlx::query("INSERT OR IGNORE INTO asset_tags(asset_id,tag,origin) SELECT value,?,'manual' FROM json_each(?)")
                    .bind(tag).bind(&ids).execute(&mut *tx).await?;
            }
        }
        for cover in covers {
            sqlx::query("INSERT INTO collection_covers(collection_id,position,name,mime_type,image)
                SELECT ?1,coalesce((SELECT max(position)+1 FROM collection_covers WHERE collection_id=?1),0),?2,?3,?4
                WHERE NOT EXISTS(SELECT 1 FROM collection_covers WHERE collection_id=?1 AND image=?4)")
                .bind(cid).bind(&cover.name).bind(cover.mime).bind(&cover.bytes).execute(&mut *tx).await?;
        }
        let record = summary(
            sqlx::query("SELECT * FROM collection_summary WHERE id=?")
                .bind(cid)
                .fetch_one(&mut *tx)
                .await?,
        )?;
        tx.commit().await?;
        Ok(record)
    }

    pub async fn delete_collection(&self, id: i64) -> Result<()> {
        self.move_to_trash(TrashSelection {
            collections: vec![id],
            ..Default::default()
        })
        .await
    }

    pub async fn add_member(&self, id: i64, asset_id: i64) -> Result<()> {
        // Selecting the parents makes a missing collection/asset a 404 rather than a new membership by name.
        sqlx::query("INSERT INTO collection_members(collection_id,asset_id) SELECT c.id,a.id FROM active_collections c,active_assets a WHERE c.id=? AND a.id=?
            ON CONFLICT(collection_id,asset_id) DO UPDATE SET asset_id=excluded.asset_id RETURNING asset_id")
            .bind(id).bind(asset_id).fetch_one(&self.pool).await?;
        Ok(())
    }

    pub async fn add_cover(&self, id: i64, name: &str, mime: &str, image: Vec<u8>) -> Result<i64> {
        Ok(sqlx::query_scalar("INSERT INTO collection_covers(collection_id,position,name,mime_type,image)
            SELECT c.id,coalesce((SELECT max(position) FROM collection_covers WHERE collection_id=c.id),-1)+1,?,?,?
            FROM active_collections c WHERE c.id=? RETURNING id")
            .bind(required(name, "Cover name")?).bind(mime).bind(image).bind(id).fetch_one(&self.pool).await?)
    }

    pub async fn cover_image(&self, id: i64, cover_id: i64) -> Result<(String, Vec<u8>)> {
        Ok(sqlx::query_as(
            "SELECT mime_type,image FROM collection_covers WHERE collection_id IN (SELECT id FROM active_collections WHERE id=?) AND id=?",
        )
        .bind(id)
        .bind(cover_id)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn remove_cover(&self, id: i64, cover_id: i64) -> Result<()> {
        sqlx::query("DELETE FROM collection_covers WHERE collection_id IN (SELECT id FROM active_collections WHERE id=?) AND id=? RETURNING id")
            .bind(id)
            .bind(cover_id)
            .fetch_one(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn order_covers(&self, id: i64, ids: &[i64]) -> Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("SELECT id FROM active_collections WHERE id=?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        let existing: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM collection_covers WHERE collection_id=? ORDER BY id",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        if sorted != existing {
            return Err(Error::Conflict(
                "排序必须包含当前合集的全部封面，且不能重复。请刷新后重试。".into(),
            ));
        }
        for (position, cover_id) in ids.iter().enumerate() {
            sqlx::query("UPDATE collection_covers SET position=? WHERE collection_id=? AND id=?")
                .bind(position as i64)
                .bind(id)
                .bind(cover_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
