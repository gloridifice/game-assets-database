mod backup;
mod collections;
mod license;
mod taxonomy;
mod trash;
pub(crate) use collections::{CollectionTarget, ImportMembers};
pub use license::{License, Permission, license_catalog};
use license::{optional_license, set_asset_license};
pub use trash::TrashSelection;
mod types;
pub use types::*;

use std::path::Path;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sqlx::{
    AssertSqlSafe, Row, SqliteConnection, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("Record not found")]
    NotFound,
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Database(sqlx::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        match &err {
            sqlx::Error::RowNotFound => Self::NotFound,
            sqlx::Error::Database(db) if db.is_unique_violation() => {
                Self::Conflict(db.message().into())
            }
            _ => Self::Database(err),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone)]
pub struct Store {
    pub(crate) pool: SqlitePool,
}

fn decode<T: DeserializeOwned>(row: &SqliteRow, column: &str) -> Result<T> {
    let raw: String = row.try_get(column)?;
    serde_json::from_str(&raw).map_err(|err| Error::Database(sqlx::Error::Decode(Box::new(err))))
}

pub(crate) fn asset(row: SqliteRow) -> Result<Asset> {
    Ok(Asset {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        kind: row.try_get("kind")?,
        description: row.try_get("description")?,
        path: row.try_get("path")?,
        format: row.try_get("format")?,
        size_bytes: row.try_get("size_bytes")?,
        preview_url: row.try_get("preview_url")?,
        rating: row.try_get::<i64, _>("rating")? as u8,
        favorite: row.try_get("favorite")?,
        license: optional_license(&row)?,
        inherit_license: row.try_get("inherit_license")?,
        license_source: row.try_get("license_source")?,
        metadata: decode(&row, "metadata")?,
        tags: decode(&row, "tag_list")?,
        tag_origins: decode(&row, "tag_origins")?,
        collections: decode(&row, "collection_list")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn required<'a>(value: &'a str, field: &str) -> Result<&'a str> {
    let value = value.trim();
    if value.is_empty() {
        return Err(Error::Invalid(format!("{field} cannot be empty")));
    }
    Ok(value)
}

fn check_rating(value: Option<u8>) -> Result<()> {
    if value.is_some_and(|n| n > 5) {
        return Err(Error::Invalid("Rating must be 0–5".into()));
    }
    Ok(())
}

impl Store {
    pub async fn open(path: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(10));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await?;
        // The web and stdio processes can open the same v1 catalog concurrently.
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut *tx)
            .await?;
        if version > 4 {
            return Err(Error::Invalid(
                "Catalog was created by a newer version".into(),
            ));
        }
        let legacy: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='asset_collections')")
            .fetch_one(&mut *tx).await?;
        if legacy || version < 4 {
            sqlx::raw_sql(
                "DROP VIEW IF EXISTS asset_detail; DROP VIEW IF EXISTS collection_summary; DROP VIEW IF EXISTS project_members;",
            )
            .execute(&mut *tx)
            .await?;
        }
        sqlx::raw_sql(include_str!("store/schema.sql"))
            .execute(&mut *tx)
            .await?;
        if legacy {
            collections::import_legacy_members(&mut tx, "main").await?;
            sqlx::query("DROP TABLE asset_collections")
                .execute(&mut *tx)
                .await?;
        }
        sqlx::raw_sql(include_str!("indexer/schema.sql"))
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(crate::model_glb::SCHEMA)
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(include_str!("share/schema.sql"))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Self { pool })
    }

    pub async fn require_active_asset(&self, id: i64) -> Result<()> {
        sqlx::query_scalar::<_, i64>("SELECT id FROM active_assets WHERE id=?")
            .bind(id)
            .fetch_one(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn require_active_download(
        &self,
        collection: Option<i64>,
        assets: &[i64],
    ) -> Result<()> {
        let visible: bool = sqlx::query_scalar("SELECT (? IS NULL OR EXISTS(SELECT 1 FROM active_collections WHERE id=?))
            AND NOT EXISTS(SELECT 1 FROM json_each(?) j WHERE j.value NOT IN (SELECT id FROM active_assets))")
            .bind(collection).bind(collection).bind(json!(assets).to_string()).fetch_one(&self.pool).await?;
        if !visible {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub async fn get(&self, id: i64) -> Result<Asset> {
        asset(
            sqlx::query("SELECT * FROM asset_detail WHERE id=?")
                .bind(id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    #[cfg(test)]
    pub async fn find_by_path(&self, path: &str) -> Result<Option<Asset>> {
        sqlx::query("SELECT * FROM asset_detail WHERE path=?")
            .bind(path)
            .fetch_optional(&self.pool)
            .await?
            .map(asset)
            .transpose()
    }

    pub async fn update(&self, id: i64, patch: AssetPatch) -> Result<Asset> {
        let name = patch
            .name
            .as_deref()
            .map(|s| required(s, "Name"))
            .transpose()?;
        let kind = patch
            .kind
            .as_deref()
            .map(|s| required(s, "Kind"))
            .transpose()?;
        check_rating(patch.rating)?;
        if patch.size_bytes.is_some_and(|n| n < 0) {
            return Err(Error::Invalid("File size must be nonnegative".into()));
        }
        let mut metadata = patch.metadata.unwrap_or_else(|| json!({}));
        let object = metadata
            .as_object_mut()
            .ok_or_else(|| Error::Invalid("Metadata must be an object".into()))?;
        for (key, value) in [
            ("review_status", patch.review_status),
            ("rating_comment", patch.rating_comment),
            ("license", patch.legacy_license),
            ("source", patch.source),
        ] {
            if let Some(value) = value {
                object.insert(key.into(), Value::String(value));
            }
        }
        let metadata = metadata.to_string();
        let mut tx = self.pool.begin().await?;
        let change = sqlx::query("UPDATE assets SET name=coalesce(?,name),kind=coalesce(?,kind),
          description=coalesce(?,description),path=coalesce(?,path),format=coalesce(?,format),
          size_bytes=coalesce(?,size_bytes),preview_url=nullif(coalesce(?,preview_url),''),
          rating=coalesce(?,rating),favorite=coalesce(?,favorite),metadata=json_patch(metadata,coalesce(?,'{}')),
          updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id IN (SELECT id FROM active_assets WHERE id=?)")
          .bind(name).bind(kind).bind(patch.description).bind(patch.path).bind(patch.format)
          .bind(patch.size_bytes).bind(patch.preview_url).bind(patch.rating.map(i64::from))
          .bind(patch.favorite).bind(metadata).bind(id).execute(&mut *tx).await?;
        if change.rows_affected() == 0 {
            return Err(Error::NotFound);
        }
        if patch.tags.is_some() {
            sqlx::query("DELETE FROM asset_tags WHERE asset_id=? AND origin='manual'")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        if patch.collections.is_some() {
            sqlx::query("DELETE FROM collection_members WHERE asset_id=? AND collection_id IN (SELECT id FROM active_collections) AND collection_id NOT IN (SELECT c.id FROM active_collections c JOIN json_each(?) n ON c.name=trim(n.value))")
                .bind(id).bind(json!(patch.collections).to_string())
                .execute(&mut *tx)
                .await?;
        }
        attach(
            &mut tx,
            id,
            patch.tags.as_deref().unwrap_or_default(),
            patch.collections.as_deref().unwrap_or_default(),
        )
        .await?;
        if let Some(source) = patch.license_source {
            sqlx::query("DELETE FROM license_sources WHERE asset_id=?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            if source.is_empty() {
                sqlx::query("INSERT INTO license_sources VALUES(?,NULL)").bind(id).execute(&mut *tx).await?;
            } else if sqlx::query("INSERT INTO license_sources SELECT m.asset_id,c.id FROM collection_members m JOIN active_collections c ON c.id=m.collection_id WHERE m.asset_id=? AND c.name=?").bind(id).bind(source).execute(&mut *tx).await?.rows_affected()==0 {
                return Err(Error::Invalid("License source must be a member collection".into()));
            }
        }
        set_asset_license(&mut tx, id, patch.license.as_ref(), patch.inherit_license).await?;
        let row = sqlx::query("SELECT * FROM asset_detail WHERE id=?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        asset(row)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.move_to_trash(TrashSelection {
            assets: vec![id],
            ..Default::default()
        })
        .await
    }

    pub async fn search(&self, query: SearchQuery) -> Result<SearchResult> {
        let (predicate, mut args) =
            crate::query::compile(&query.q, query.include_descendants).map_err(Error::Invalid)?;
        let mut filters = Vec::new();
        if !predicate.is_empty() {
            filters.push(predicate);
        }
        if !query.kinds.is_empty() {
            filters.push("a.kind IN (SELECT value FROM json_each(?))".into());
            args.push(json!(query.kinds).to_string());
        }
        for (group, join, negate) in [
            (&query.tags_all, " AND ", false),
            (&query.tags_any, " OR ", false),
            (&query.tags_not, " OR ", true),
        ] {
            if group.is_empty() {
                continue;
            }
            let mut parts = Vec::new();
            for tag in group {
                let (part, binds) = crate::query::tag_filter(tag, query.include_descendants);
                parts.push(part);
                args.extend(binds);
            }
            filters.push(format!(
                "{}({})",
                if negate { "NOT " } else { "" },
                parts.join(join)
            ));
        }
        if let Some(permission) = query.permission {
            filters.push("coalesce(json_extract(a.license,'$.permission'),'unknown')=?".into());
            args.push(permission.key().into());
        }
        if let Some(rating) = query.min_rating {
            check_rating(Some(rating))?;
            filters.push("a.rating>=CAST(? AS INTEGER)".into());
            args.push(rating.to_string());
        }
        if let Some(rating) = query.max_rating {
            check_rating(Some(rating))?;
            filters.push("a.rating<=CAST(? AS INTEGER)".into());
            args.push(rating.to_string());
        }
        if let Some(project_id) = query.project_id {
            let (predicate, binds) = crate::query::compile(&format!("project:{project_id}"), true)
                .map_err(Error::Invalid)?;
            filters.push(predicate);
            args.extend(binds);
        }
        if let Some(favorite) = query.favorite {
            filters.push("a.favorite=CAST(? AS INTEGER)".into());
            args.push(i64::from(favorite).to_string());
        }
        if let Some(collection) = query.collection {
            filters.push(crate::query::COLLECTION_FILTER.into());
            args.push(collection);
        }
        if let Some(id) = query.collection_id {
            filters.push(
                "a.id IN (SELECT asset_id FROM collection_members WHERE collection_id IN (SELECT id FROM active_collections WHERE id=?))".into(),
            );
            args.push(id.to_string());
        }
        if let Some(root_id) = query.root_id {
            filters.push(
                "EXISTS (SELECT 1 FROM asset_files f WHERE f.asset_id=a.id AND f.root_id=?)".into(),
            );
            args.push(root_id);
        }
        let page = query.page.max(1);
        let page_size = query.page_size.clamp(1, 200);
        if filters.len() == 1 && query.sort == "relevance" {
            if let Some(terms) = crate::query::fulltext_query(&query.q) {
                return self.fulltext_page(terms, page, page_size).await;
            }
        }
        let ranking = if query.sort == "relevance" {
            crate::query::ranking_terms(&query.q)
        } else {
            None
        };
        let order = match query.sort.as_str() {
            "relevance" if ranking.is_some() => {
                "coalesce(matches.weight,0),a.updated_at DESC,a.id DESC"
            }
            "relevance" => "a.updated_at DESC,a.id DESC",
            "updated" | "" => "a.updated_at DESC,a.id DESC",
            "created" => "a.created_at DESC,a.id DESC",
            "name" => "a.name COLLATE NOCASE,a.id",
            "rating" => "a.rating DESC,a.name COLLATE NOCASE,a.id",
            "size" => "a.size_bytes DESC,a.id",
            sort => return Err(Error::Invalid(format!("Unknown sort order: {sort}"))),
        };
        let where_sql = if filters.is_empty() {
            "1".into()
        } else {
            filters
                .into_iter()
                .map(|f| format!("({f})"))
                .collect::<Vec<_>>()
                .join(" AND ")
        };
        let mut tx = self.pool.begin().await?;
        let mut count = sqlx::query_scalar::<_, i64>(AssertSqlSafe(format!(
            "SELECT count(*) FROM asset_detail a WHERE {where_sql}"
        )));
        let (rank_cte, rank_join) = if ranking.is_some() {
            (
                "WITH matches AS MATERIALIZED (SELECT rowid AS id,bm25(asset_fts,8,2,1,3) AS weight FROM asset_fts WHERE asset_fts MATCH ?)",
                "LEFT JOIN matches ON matches.id=a.id",
            )
        } else {
            ("", "")
        };
        let mut rows = sqlx::query(AssertSqlSafe(format!(
            "{rank_cte} SELECT a.* FROM asset_detail a {rank_join} WHERE {where_sql} ORDER BY {order} LIMIT ? OFFSET ?"
        )));
        if let Some(ranking) = ranking {
            rows = rows.bind(ranking);
        }
        for arg in args {
            count = count.bind(arg.clone());
            rows = rows.bind(arg);
        }
        let total = count.fetch_one(&mut *tx).await? as u64;
        let rows = rows
            .bind(i64::from(page_size))
            .bind(i64::from(page - 1) * i64::from(page_size))
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(SearchResult {
            items: rows.into_iter().map(asset).collect::<Result<_>>()?,
            total,
            page,
            page_size,
        })
    }

    async fn fulltext_page(
        &self,
        terms: String,
        page: u32,
        page_size: u32,
    ) -> Result<SearchResult> {
        let mut tx = self.pool.begin().await?;
        let total: i64 =
            sqlx::query_scalar("SELECT count(*) FROM asset_fts WHERE asset_fts MATCH ?")
                .bind(&terms)
                .fetch_one(&mut *tx)
                .await?;
        // Rank document IDs first. Fetch tag lists and metadata for the requested page only.
        let rows=sqlx::query("WITH page(id,weight) AS MATERIALIZED (
            SELECT rowid,bm25(asset_fts,8,2,1,3) FROM asset_fts WHERE asset_fts MATCH ?
            ORDER BY 2,1 DESC LIMIT ? OFFSET ?)
            SELECT a.* FROM page JOIN asset_detail a ON a.id=page.id ORDER BY page.weight,page.id DESC")
            .bind(terms).bind(i64::from(page_size)).bind(i64::from(page-1)*i64::from(page_size))
            .fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(SearchResult {
            items: rows.into_iter().map(asset).collect::<Result<_>>()?,
            total: total as u64,
            page,
            page_size,
        })
    }

    pub async fn stats(&self) -> Result<Stats> {
        let rows = sqlx::query(
            "SELECT kind,count(*) AS n,sum(favorite) AS favorites FROM active_assets GROUP BY kind",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut stats = Stats {
            total: 0,
            favorites: 0,
            types: Default::default(),
        };
        for row in rows {
            let n = row.try_get::<i64, _>("n")? as u64;
            stats.total += n;
            stats.favorites += row.try_get::<i64, _>("favorites")? as u64;
            stats.types.insert(row.try_get("kind")?, n);
        }
        Ok(stats)
    }
}

pub(crate) async fn ensure_tag(db: &mut SqliteConnection, tag: &str) -> Result<String> {
    let tag = required(tag, "Tag")?;
    Ok(sqlx::query_scalar(
        "INSERT INTO tags(name) VALUES(coalesce((SELECT tag FROM tag_aliases WHERE alias=?),?))
        ON CONFLICT(name) DO UPDATE SET name=tags.name RETURNING name",
    )
    .bind(tag)
    .bind(tag)
    .fetch_one(db)
    .await?)
}

async fn attach(
    db: &mut SqliteConnection,
    id: i64,
    tags: &[String],
    collections: &[String],
) -> Result<()> {
    for tag in tags {
        let canonical = ensure_tag(db, tag).await?;
        sqlx::query("INSERT OR IGNORE INTO asset_tags(asset_id,tag,origin) VALUES(?,?,'manual')")
            .bind(id)
            .bind(canonical)
            .execute(&mut *db)
            .await?;
    }
    for collection in collections {
        let cid = collections::ensure_collection(db, collection).await?;
        sqlx::query("INSERT OR IGNORE INTO collection_members(asset_id,collection_id) VALUES(?,?)")
            .bind(id)
            .bind(cid)
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}
#[cfg(test)]
mod tests;
