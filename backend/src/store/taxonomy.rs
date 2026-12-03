use super::*;

impl Store {
    pub async fn tags(&self) -> Result<Vec<TagCount>> {
        let rows=sqlx::query("SELECT t.*, (SELECT count(DISTINCT asset_id) FROM asset_tags a JOIN active_assets aa ON aa.id=a.asset_id WHERE a.tag=t.name) AS n,
             (SELECT count(*) FROM collection_tags ct JOIN active_collections ac ON ac.id=ct.collection_id WHERE ct.tag=t.name) AS collections,
             (SELECT json_group_array(alias) FROM (SELECT alias FROM tag_aliases WHERE tag=t.name ORDER BY alias)) AS aliases
             FROM tags t ORDER BY t.name").fetch_all(&self.pool).await?;
        rows.into_iter()
            .map(|r| {
                Ok(TagCount {
                    name: r.try_get("name")?,
                    count: r.try_get::<i64, _>("n")? as u64,
                    collection_count: r.try_get::<i64, _>("collections")? as u64,
                    color: r.try_get("color")?,
                    description: r.try_get("description")?,
                    aliases: decode(&r, "aliases")?,
                })
            })
            .collect()
    }

    pub async fn put_tag(&self, tag: TagInfo) -> Result<()> {
        let name = required(&tag.name, "Tag")?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        reject_existing_alias(&mut tx, name).await?;
        sqlx::query(
            "INSERT INTO tags(name,color,description) VALUES(?,?,?)
           ON CONFLICT(name) DO UPDATE SET color=excluded.color, description=excluded.description",
        )
        .bind(name)
        .bind(tag.color)
        .bind(tag.description)
        .execute(&mut *tx)
        .await?;
        replace_aliases(&mut tx, name, &tag.aliases).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn patch_tag(
        &self,
        old: &str,
        new_name: Option<&str>,
        color: Option<&str>,
        description: Option<&str>,
        aliases: Option<&[String]>,
    ) -> Result<()> {
        let old = required(old, "Source tag")?;
        let target = required(new_name.unwrap_or(old), "Target tag")?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let renamed = old != target;
        if renamed {
            rename(&mut tx, old, target).await?;
        }
        let result=sqlx::query("UPDATE tags SET color=coalesce(?,color),description=coalesce(?,description) WHERE name=?")
            .bind(color).bind(description).bind(target).execute(&mut *tx).await?;
        if result.rows_affected() == 0 && !renamed {
            return Err(Error::NotFound);
        }
        if let Some(aliases) = aliases {
            let mut aliases = aliases.to_vec();
            if renamed {
                aliases.retain(|alias| !alias.trim().eq_ignore_ascii_case(target));
            }
            if renamed
                && !old.eq_ignore_ascii_case(target)
                && !aliases.iter().any(|a| a.eq_ignore_ascii_case(old))
            {
                aliases.push(old.to_owned());
            }
            replace_aliases(&mut tx, target, &aliases).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn remove_tag(&self, name: &str) -> Result<()> {
        if sqlx::query("DELETE FROM tags WHERE name=?")
            .bind(name)
            .execute(&self.pool)
            .await?
            .rows_affected()
            == 0
        {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub async fn batch_edit(&self, mut edit: BatchEdit) -> Result<u64> {
        check_rating(edit.rating)?;
        edit.ids.sort_unstable();
        edit.ids.dedup();
        let mut tx = self.pool.begin().await?;
        for &id in &edit.ids {
            let updated = sqlx::query(
                "UPDATE assets SET rating=coalesce(?,rating),favorite=coalesce(?,favorite),
               metadata=CASE WHEN ? IS NULL THEN metadata ELSE json_set(metadata,'$.license',?) END,
               updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id IN (SELECT id FROM active_assets WHERE id=?)",
            )
            .bind(edit.rating.map(i64::from))
            .bind(edit.favorite)
            .bind(&edit.legacy_license)
            .bind(&edit.legacy_license)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            if updated.rows_affected() == 0 {
                return Err(Error::NotFound);
            }
            set_asset_license(&mut tx, id, edit.license.as_ref(), false).await?;
            for tag in &edit.remove_tags {
                sqlx::query("DELETE FROM asset_tags WHERE asset_id=? AND origin='manual' AND tag=coalesce((SELECT tag FROM tag_aliases WHERE alias=?),?)")
                    .bind(id).bind(tag).bind(tag).execute(&mut *tx).await?;
            }
            for collection in &edit.remove_collections {
                sqlx::query("DELETE FROM collection_members WHERE asset_id=? AND collection_id=(SELECT id FROM active_collections WHERE name=?)")
                    .bind(id)
                    .bind(collection)
                    .execute(&mut *tx)
                    .await?;
            }
            attach(&mut tx, id, &edit.add_tags, &edit.add_collections).await?;
        }
        tx.commit().await?;
        Ok(edit.ids.len() as u64)
    }

    pub async fn saved_queries(&self) -> Result<Vec<SavedQuery>> {
        sqlx::query("SELECT id,name,query FROM saved_queries ORDER BY name")
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(saved)
            .collect()
    }

    pub async fn save_query(&self, name: &str, query: SearchQuery) -> Result<SavedQuery> {
        let name = required(name, "Query name")?;
        crate::query::compile(&query.q, query.include_descendants).map_err(Error::Invalid)?;
        saved(
            sqlx::query("INSERT INTO saved_queries(name,query) VALUES(?,?) RETURNING *")
                .bind(name)
                .bind(json!(query).to_string())
                .fetch_one(&self.pool)
                .await?,
        )
    }

    pub async fn update_query(
        &self,
        id: i64,
        name: &str,
        query: SearchQuery,
    ) -> Result<SavedQuery> {
        let name = required(name, "Query name")?;
        crate::query::compile(&query.q, query.include_descendants).map_err(Error::Invalid)?;
        saved(
            sqlx::query("UPDATE saved_queries SET name=?,query=? WHERE id=? RETURNING *")
                .bind(name)
                .bind(json!(query).to_string())
                .bind(id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    pub async fn delete_query(&self, id: i64) -> Result<()> {
        if sqlx::query("DELETE FROM saved_queries WHERE id=?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected()
            == 0
        {
            return Err(Error::NotFound);
        }
        Ok(())
    }
}

async fn reject_existing_alias(db: &mut SqliteConnection, name: &str) -> Result<()> {
    let claimed: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM tag_aliases WHERE alias=?)")
            .bind(name)
            .fetch_one(db)
            .await?;
    if claimed {
        return Err(Error::Conflict(format!("An alias already uses {name}")));
    }
    Ok(())
}

fn saved(row: SqliteRow) -> Result<SavedQuery> {
    Ok(SavedQuery {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        query: decode(&row, "query")?,
    })
}

async fn replace_aliases(db: &mut SqliteConnection, name: &str, aliases: &[String]) -> Result<()> {
    sqlx::query("DELETE FROM tag_aliases WHERE tag=?")
        .bind(name)
        .execute(&mut *db)
        .await?;
    for alias in aliases {
        let alias = required(alias, "Alias")?;
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM tags WHERE name=?)")
            .bind(alias)
            .fetch_one(&mut *db)
            .await?;
        if exists {
            return Err(Error::Conflict(format!("Tag already uses alias {alias}")));
        }
        sqlx::query("INSERT INTO tag_aliases(alias,tag) VALUES(?,?)")
            .bind(alias)
            .bind(name)
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}
async fn rename(db: &mut SqliteConnection, from: &str, to: &str) -> Result<()> {
    let from = required(from, "Source tag")?;
    let to = required(to, "Target tag")?;
    let is_descendant = |name: &str, ancestor: &str| {
        name.to_ascii_lowercase()
            .strip_prefix(&ancestor.to_ascii_lowercase())
            .is_some_and(|s| s.starts_with(['/', ':']))
    };
    if is_descendant(to, from) {
        return Err(Error::Invalid(
            "Choose a destination outside the source tag branch".into(),
        ));
    }
    let rows=sqlx::query("SELECT name,color,description FROM tags WHERE name=?
            OR lower(substr(name,1,length(?)+1)) IN (lower(?)||'/',lower(?)||':') ORDER BY length(name)")
            .bind(from).bind(from).bind(from).bind(from).fetch_all(&mut *db).await?;
    if rows.is_empty() {
        return Err(Error::NotFound);
    }
    for row in rows {
        let old: String = row.try_get("name")?;
        let target = format!("{}{}", to, &old[from.len()..]);
        if old == target {
            continue;
        }
        // A tag can be renamed back to one of its previous names.
        sqlx::query("DELETE FROM tag_aliases WHERE alias=? AND tag=?")
            .bind(&target)
            .bind(&old)
            .execute(&mut *db)
            .await?;
        reject_existing_alias(&mut *db, &target).await?;
        if old.eq_ignore_ascii_case(&target) {
            sqlx::query("UPDATE tags SET name=? WHERE name=?")
                .bind(&target)
                .bind(&old)
                .execute(&mut *db)
                .await?;
            continue;
        }
        sqlx::query("INSERT OR IGNORE INTO tags(name,color,description) VALUES(?,?,?)")
            .bind(&target)
            .bind(row.try_get::<String, _>("color")?)
            .bind(row.try_get::<String, _>("description")?)
            .execute(&mut *db)
            .await?;
        sqlx::query(
            "INSERT OR IGNORE INTO asset_tags(asset_id,tag,origin)
                SELECT asset_id,?,origin FROM asset_tags WHERE tag=?",
        )
        .bind(&target)
        .bind(&old)
        .execute(&mut *db)
        .await?;
        sqlx::query("INSERT OR IGNORE INTO collection_tags(collection_id,tag) SELECT collection_id,? FROM collection_tags WHERE tag=?")
            .bind(&target).bind(&old).execute(&mut *db).await?;
        sqlx::query("UPDATE tag_aliases SET tag=? WHERE tag=?")
            .bind(&target)
            .bind(&old)
            .execute(&mut *db)
            .await?;
        sqlx::query("DELETE FROM tags WHERE name=?")
            .bind(&old)
            .execute(&mut *db)
            .await?;
        sqlx::query("INSERT INTO tag_aliases(alias,tag) VALUES(?,?)")
            .bind(&old)
            .bind(&target)
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}
