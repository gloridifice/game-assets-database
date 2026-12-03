use super::{
    Indexer, Root,
    extract::{local_path, modified},
    scan::sidecar,
};
use crate::store::Store;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sqlx::Row;
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub async fn asset_files(store: &Store, id: i64) -> Result<Value> {
    store.require_active_asset(id).await?;
    let rows=sqlx::query("SELECT f.*,r.path,r.single_file FROM asset_files f JOIN index_sources r ON r.id=f.root_id JOIN active_assets a ON a.id=f.asset_id WHERE f.asset_id=? AND NOT (a.kind='project' AND a.format='unity' AND f.role='primary') ORDER BY f.role<>'primary',relative_path")
        .bind(id).fetch_all(&store.pool).await?;
    let files=rows.iter().map(|r| {
        let root=PathBuf::from(r.get::<String,_>("path")); let single=r.get::<bool,_>("single_file");
        let base=if single {root.parent().unwrap_or(&root)} else {&root};
        let relative=r.get::<String,_>("relative_path"); let path=base.join(&relative);
        json!({"asset_id":id,"root_id":r.get::<String,_>("root_id"),"relative_path":relative,
            "name":path.file_name().unwrap_or_default().to_string_lossy(),"path":local_path(&path),"role":r.get::<String,_>("role"),
            "size_bytes":r.get::<i64,_>("size_bytes"),"modified_at":r.get::<i64,_>("modified_at")/1_000_000_000,
            "missing":r.get::<bool,_>("missing")})
    }).collect();
    Ok(Value::Array(files))
}
pub async fn asset_relations(store: &Store, id: i64) -> Result<Value> {
    store.require_active_asset(id).await?;
    let rows=sqlx::query("SELECT r.*,a.name,a.path,a.kind AS asset_kind FROM relations r JOIN active_assets a ON a.id=CASE WHEN r.source_id=?1 THEN r.target_id ELSE r.source_id END WHERE (r.source_id=?1 OR r.target_id=?1) AND ?1 IN (SELECT id FROM active_assets) ORDER BY r.kind,a.name")
        .bind(id).fetch_all(&store.pool).await?;
    Ok(Value::Array(rows.iter().map(|r| json!({"source_id":r.get::<i64,_>("source_id"),"target_id":r.get::<i64,_>("target_id"),
        "kind":r.get::<String,_>("kind"),"origin":r.get::<String,_>("origin"),"name":r.get::<String,_>("name"),"path":r.get::<String,_>("path"),"asset_kind":r.get::<String,_>("asset_kind")})).collect()))
}
pub async fn project_assets(store: &Store, id: i64, offset: usize, limit: usize) -> Result<Value> {
    let mut tx = store.pool.begin().await?;
    sqlx::query_scalar::<_, i64>("SELECT id FROM active_assets WHERE id=? AND kind='project'")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM project_members WHERE project_id=?")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    let items = sqlx::query("SELECT a.* FROM project_members m JOIN asset_detail a ON m.asset_id=a.id WHERE m.project_id=? ORDER BY a.name,a.id LIMIT ? OFFSET ?")
        .bind(id).bind(limit.clamp(1,500) as i64).bind(offset as i64).fetch_all(&mut *tx).await?
        .into_iter().map(crate::store::asset).collect::<crate::store::Result<Vec<_>>>()?;
    tx.commit().await?;
    Ok(json!({"items":items,"total":total,"offset":offset,"limit":limit.clamp(1,500)}))
}

impl Indexer {
    pub async fn package_entries(
        &self,
        id: i64,
        filter: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        self.store.require_active_asset(id).await?;
        let total:i64=sqlx::query_scalar("SELECT count(*) FROM archive_members WHERE asset_id IN (SELECT id FROM active_assets WHERE id=?) AND instr(lower(path),lower(?))>0")
            .bind(id).bind(filter).fetch_one(self.pool()).await?;
        let limit = limit.clamp(1, 500);
        let rows=sqlx::query("SELECT path,kind,size_bytes,compressed_bytes FROM archive_members WHERE asset_id IN (SELECT id FROM active_assets WHERE id=?) AND instr(lower(path),lower(?))>0 ORDER BY ordinal LIMIT ? OFFSET ?")
            .bind(id).bind(filter).bind(limit as i64).bind(offset as i64).fetch_all(self.pool()).await?;
        let items:Vec<_>=rows.into_iter().map(|r| json!({"path":r.get::<String,_>("path"),"kind":r.get::<String,_>("kind"),"size_bytes":r.get::<i64,_>("size_bytes"),"compressed_bytes":r.get::<i64,_>("compressed_bytes")})).collect();
        Ok(json!({"items":items,"total":total,"offset":offset,"limit":limit}))
    }
    pub async fn add_relation(&self, source: i64, target: i64, kind: &str) -> Result<Value> {
        ensure!(source != target, "An asset cannot reference itself");
        ensure!(
            matches!(
                kind,
                "contains"
                    | "depends_on"
                    | "uses_texture"
                    | "uses_material"
                    | "belongs_to_project"
                    | "variant_of"
                    | "derived_from"
                    | "related_to"
            ),
            "Unknown relation kind"
        );
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM active_assets WHERE id IN (?,?)")
            .bind(source)
            .bind(target)
            .fetch_one(&mut *tx)
            .await?;
        ensure!(count == 2, crate::store::Error::NotFound);
        sqlx::query("INSERT OR IGNORE INTO relations(source_id,target_id,kind,origin) VALUES(?,?,?,'manual')")
            .bind(source).bind(target).bind(kind).execute(&mut *tx).await?;
        tx.commit().await?;
        self.relations(source).await
    }
    pub async fn remove_relation(&self, source: i64, target: i64, kind: &str) -> Result<Value> {
        sqlx::query("DELETE FROM relations WHERE source_id IN (SELECT id FROM active_assets WHERE id=?) AND target_id IN (SELECT id FROM active_assets WHERE id=?) AND kind=? AND origin='manual'")
            .bind(source).bind(target).bind(kind).execute(self.pool()).await?;
        self.relations(source).await
    }
    pub async fn relink(&self, id: i64, path: &Path) -> Result<Value> {
        let _guard = self.pause_scanning().await?;
        self.require_no_pending_purge().await?;
        let actual = PathBuf::from(local_path(&path.canonicalize()?));
        ensure!(actual.is_file(), "Choose an existing file");
        let asset = self.store.get(id).await?;
        if Path::new(&asset.path) == actual && asset.metadata["status"] == "available" {
            return Ok(serde_json::to_value(asset)?);
        }
        ensure!(
            asset.metadata["status"] == "missing" || !Path::new(&asset.path).try_exists()?,
            "Only a missing asset can be relinked"
        );
        let rows =
            sqlx::query("SELECT * FROM index_sources WHERE enabled=1 AND package_files IS NULL ORDER BY length(path) DESC")
                .fetch_all(self.pool())
                .await?;
        let root = rows
            .iter()
            .map(Root::from_row)
            .find(|r| actual == r.path || !r.single && actual.starts_with(&r.path))
            .context("Choose a file inside an enabled asset root")?;
        let relative = actual
            .strip_prefix(root.base())?
            .to_string_lossy()
            .replace('\\', "/");
        let name = local_path(&actual);
        let input = root.clone();
        let data = self.data_dir.clone();
        let candidate = actual.clone();
        ensure!(
            tokio::task::spawn_blocking(
                move || super::scan::inventory(&input, &data).map(|scan| scan.includes(&candidate))
            )
            .await??,
            "File is excluded by this root's scan settings"
        );
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let duplicate: Option<i64> =
            sqlx::query_scalar("SELECT id FROM assets WHERE path=? AND id<>?")
                .bind(&name)
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(other) = duplicate {
            return Err(crate::store::Error::Conflict(format!(
                "目标文件已关联资产 #{other}；不会覆盖或删除现有记录"
            ))
            .into());
        }
        let active: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM active_assets WHERE id=?)")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        ensure!(active, crate::store::Error::NotFound);
        let excluded: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM index_exclusions WHERE path=?)")
                .bind(super::path_key(&name))
                .fetch_one(&mut *tx)
                .await?;
        ensure!(
            !excluded,
            "This file was previously purged; relink to an unregistered replacement"
        );
        sqlx::query("DELETE FROM asset_files WHERE asset_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE assets SET path=?,metadata=json_set(metadata,'$.status','missing') WHERE id=?",
        )
        .bind(&name)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO asset_files(asset_id,root_id,relative_path,role,size_bytes,modified_at,missing) VALUES(?,?,?,'primary',0,-1,1)")
            .bind(id).bind(&root.id).bind(relative).execute(&mut *tx).await?;
        sqlx::query("UPDATE scan_roots SET signature='' WHERE id=?")
            .bind(&root.id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.run_scan(&root.id, None, false).await?;
        Ok(serde_json::to_value(self.store.get(id).await?)?)
    }
    pub async fn file_path(&self, id: i64, relative: Option<&str>) -> Result<PathBuf> {
        self.store.require_active_asset(id).await?;
        let rows=sqlx::query("SELECT r.*,f.relative_path,f.role FROM asset_files f JOIN index_sources r ON r.id=f.root_id JOIN active_assets a ON a.id=f.asset_id WHERE f.asset_id=? AND f.missing=0 AND NOT (a.kind='project' AND a.format='unity' AND f.role='primary') ORDER BY f.role<>'primary',f.role<>'albedo'")
            .bind(id).fetch_all(self.pool()).await?;
        let primary = rows.first().context("Asset file unavailable")?;
        let home = Root::from_row(primary);
        let main = home.base().join(primary.get::<String, _>("relative_path"));
        let from_primary = relative
            .and_then(|r| main.parent().map(|p| p.join(r)))
            .map(|p| super::extract::lexical_path(&p));
        for r in &rows {
            let root = Root::from_row(r);
            let stored = r.get::<String, _>("relative_path");
            let candidate = root.base().join(&stored);
            let requested = match relative {
                Some(value) => value == stored || from_primary.as_ref() == Some(&candidate),
                None => candidate == main,
            };
            if !requested {
                continue;
            }
            let Ok(actual) = candidate.canonicalize() else {
                continue;
            };
            if !actual.is_file() {
                continue;
            }
            let normalized = PathBuf::from(local_path(&actual));
            if normalized != candidate
                || root.single && root.path != normalized
                || !root.single && !normalized.starts_with(&root.path)
            {
                continue;
            }
            return Ok(actual);
        }
        bail!("File does not belong to this asset or is unavailable")
    }
    pub async fn thumbnail(&self, id: &str) -> Result<Option<PathBuf>> {
        let aid: i64 = id.parse()?;
        let asset = self.store.get(aid).await?;
        let source = if asset.kind == "model" {
            let model = self.file_path(aid, None).await?;
            let candidate = sidecar(&model);
            if !candidate.exists() {
                return self.cached_model_thumbnail(aid, &asset.format).await;
            }
            let actual = candidate.canonicalize()?;
            ensure!(
                actual.starts_with(model.parent().unwrap_or(&model)),
                "Preview sidecar outside asset directory"
            );
            return Ok(Some(actual));
        } else if matches!(asset.kind.as_str(), "texture" | "material") {
            self.file_path(aid, None).await?
        } else {
            return Ok(None);
        };
        let revision = modified(&fs::metadata(&source)?);
        let cache = self.data_dir.join("thumbnails");
        let output = cache.join(format!("v2-{aid}-{revision}.png"));
        if output.is_file() {
            return Ok(Some(output));
        }
        let _guard = self.pause_scanning().await?;
        self.store.require_active_asset(aid).await?;
        if output.is_file() {
            return Ok(Some(output));
        }
        let limit: Option<String> =
            sqlx::query_scalar("SELECT value FROM app_settings WHERE key='cacheLimitMb'")
                .fetch_optional(self.pool())
                .await
                .unwrap_or_default();
        let max_bytes = limit
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(512)
            .max(1)
            .saturating_mul(1024 * 1024);
        let target = output.clone();
        let usage = self.cache_bytes.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            fs::create_dir_all(&cache)?;
            let image = image::ImageReader::open(source)?
                .with_guessed_format()?
                .decode()?;
            let temporary = cache.join(format!(".{}.tmp", Uuid::new_v4()));
            // Preserve the original texels for browser-side nearest-neighbor enlargement.
            let small = if image.width().min(image.height()) < 128 {
                if image.width().max(image.height()) <= 384 {
                    image
                } else {
                    image.resize(384, 384, image::imageops::FilterType::Nearest)
                }
            } else {
                image.thumbnail(384, 384)
            };
            small.save_with_format(&temporary, image::ImageFormat::Png)?;
            if let Err(error) = fs::rename(&temporary, &target) {
                let _ = fs::remove_file(&temporary);
                if !target.exists() {
                    return Err(error.into());
                }
            }
            let mut bytes = usage.lock().unwrap();
            let added = fs::metadata(&target)?.len();
            *bytes = Some(match *bytes {
                Some(previous) if previous.saturating_add(added) <= max_bytes => previous + added,
                _ => trim_cache(&cache, &target, max_bytes)?,
            });
            Ok(())
        })
        .await??;
        Ok(Some(output))
    }
}
pub(super) fn trim_cache(dir: &Path, current: &Path, max_bytes: u64) -> Result<u64> {
    let mut entries = Vec::new();
    let mut bytes = 0u64;
    for item in fs::read_dir(dir)?.flatten() {
        let path = item.path();
        if !path.extension().is_some_and(|e| e == "png" || e == "webp")
            || item.file_type().is_ok_and(|f| f.is_symlink())
        {
            continue;
        }
        if let Ok(meta) = item.metadata() {
            bytes += meta.len();
            if path != current {
                entries.push((modified(&meta), meta.len(), path));
            }
        }
    }
    if bytes > max_bytes {
        entries.sort_by_key(|item| item.0);
        for (_, size, path) in entries {
            if bytes <= max_bytes.saturating_mul(9) / 10 {
                break;
            }
            if fs::remove_file(path).is_ok() {
                bytes = bytes.saturating_sub(size);
            }
        }
    }
    Ok(bytes)
}
