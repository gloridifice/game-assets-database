use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use super::format::*;
use crate::indexer::local_path;

#[derive(Serialize)]
pub(super) struct Plan {
    collections: BTreeMap<i64, String>,
    tags: BTreeMap<String, TagPlan>,
}

#[derive(Serialize)]
struct TagPlan {
    definition: Tag,
    reuse: bool,
}

fn key(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn free(name: &str, occupied: &HashSet<String>, reserved: &HashSet<String>) -> String {
    (2..)
        .map(|i| format!("{name} ({i})"))
        .find(|n| !occupied.contains(&key(n)) && !reserved.contains(&key(n)))
        .unwrap()
}

pub(super) async fn plan(db: &mut SqliteConnection, m: &Manifest) -> Result<Plan> {
    let mut occupied: HashSet<_> = sqlx::query_scalar::<_, String>("SELECT name FROM collections")
        .fetch_all(&mut *db)
        .await?
        .iter()
        .map(|n| key(n))
        .collect();
    let reserved = m.collections.iter().map(|c| key(&c.name)).collect();
    let mut collections = BTreeMap::new();
    for c in &m.collections {
        let name = if occupied.contains(&key(&c.name)) {
            free(&c.name, &occupied, &reserved)
        } else {
            c.name.clone()
        };
        occupied.insert(key(&name));
        collections.insert(c.id, name);
    }
    let mut existing = HashMap::new();
    occupied.clear();
    for row in sqlx::query("SELECT t.name,t.color,t.description,(SELECT json_group_array(alias) FROM (SELECT alias FROM tag_aliases WHERE tag=t.name ORDER BY alias)) FROM tags t").fetch_all(&mut *db).await? {
        let mut tag = Tag { name:row.get(0),color:row.get(1),description:row.get(2),aliases:serde_json::from_str(row.get(3))? };
        tag.aliases.sort();
        occupied.extend(std::iter::once(&tag.name).chain(&tag.aliases).map(|n|key(n)));
        existing.insert(key(&tag.name),tag);
    }
    let reserved: HashSet<_> = m
        .tags
        .iter()
        .flat_map(|t| std::iter::once(&t.name).chain(&t.aliases))
        .map(|n| key(n))
        .collect();
    let mut ordered: Vec<_> = m.tags.iter().collect();
    ordered.sort_by_key(|t| (t.name.len(), &t.name));
    let mut tags = BTreeMap::<String, TagPlan>::new();
    let mut parents = HashMap::<String, String>::new();
    for original in ordered {
        let mut definition = original.clone();
        definition.aliases.sort();
        for (i, _) in original.name.rmatch_indices(['/', ':']) {
            if let Some(parent) = parents.get(&key(&original.name[..i])) {
                definition.name = format!("{parent}{}", &original.name[i..]);
                break;
            }
        }
        let reuse = existing.get(&key(&definition.name)) == Some(&definition);
        if !reuse {
            if occupied.contains(&key(&definition.name))
                || (definition.name != original.name && reserved.contains(&key(&definition.name)))
            {
                definition.name = free(&definition.name, &occupied, &reserved);
            }
            occupied.insert(key(&definition.name));
            // Canonical names are reserved before aliases are allocated, including names used later in this package.
            for alias in &mut definition.aliases {
                if occupied.contains(&key(alias)) {
                    *alias = free(alias, &occupied, &reserved);
                }
                occupied.insert(key(alias));
            }
        }
        parents.insert(key(&original.name), definition.name.clone());
        tags.insert(original.name.clone(), TagPlan { definition, reuse });
    }
    Ok(Plan { collections, tags })
}

impl Plan {
    pub(super) fn preview(&self, m: &Manifest) -> Result<Value> {
        let collection_renames: Vec<_> = m
            .collections
            .iter()
            .filter_map(|c| {
                let new = &self.collections[&c.id];
                (new != &c.name).then(|| json!({"from":c.name,"to":new}))
            })
            .collect();
        let tags: Vec<_> = m.tags.iter().filter_map(|tag| {
            let plan = &self.tags[&tag.name];
            let new = &plan.definition;
            let mut aliases = tag.aliases.clone();
            aliases.sort();
            (plan.reuse || tag.name != new.name || aliases != new.aliases).then(||json!({"from":tag.name,"to":new.name,"reuse":plan.reuse,"aliases":aliases.into_iter().zip(&new.aliases).filter(|(a,b)|a!=*b).map(|(a,b)|json!({"from":a,"to":b})).collect::<Vec<_>>()}))
        }).collect();
        Ok(
            json!({"counts":m.counts(),"collection_renames":collection_renames,"tags":tags,
            "license_adjustments":m.assets.iter().filter_map(|a|a.license.as_ref()).chain(m.collections.iter().filter_map(|c|c.license.as_ref())).filter(|l|l.purchased).count()}),
        )
    }
}

pub(super) async fn publish(
    db: &mut SqliteConnection,
    m: &Manifest,
    plan: &Plan,
    stage: &Path,
    destination: &Path,
) -> Result<Value> {
    let mut collection_ids = HashMap::new();
    let mut ids = Vec::new();
    for c in &m.collections {
        let id: i64 = sqlx::query_scalar("INSERT INTO collections(name) VALUES(?) RETURNING id")
            .bind(&plan.collections[&c.id])
            .fetch_one(&mut *db)
            .await?;
        ids.push(id);
        collection_ids.insert(c.id, id);
        if let Some(license) = &c.license {
            sqlx::query("INSERT INTO collection_licenses VALUES(?,?)")
                .bind(id)
                .bind(license.encoded(true)?)
                .execute(&mut *db)
                .await?;
        }
    }
    for p in plan.tags.values().filter(|p| !p.reuse) {
        let tag = &p.definition;
        sqlx::query("INSERT INTO tags VALUES(?,?,?)")
            .bind(&tag.name)
            .bind(&tag.color)
            .bind(&tag.description)
            .execute(&mut *db)
            .await?;
        for alias in &tag.aliases {
            sqlx::query("INSERT INTO tag_aliases VALUES(?,?)")
                .bind(alias)
                .bind(&tag.name)
                .execute(&mut *db)
                .await?;
        }
    }
    for c in &m.covers {
        let bytes = tokio::fs::read(stage.join(&c.entry)).await?;
        sqlx::query("INSERT INTO collection_covers(collection_id,position,name,mime_type,image) VALUES(?,?,?,?,?)")
            .bind(collection_ids[&c.collection]).bind(c.position).bind(&c.name).bind(&c.mime).bind(bytes).execute(&mut *db).await?;
    }
    let portable = |path: &str| local_path(&destination.join(path));
    let mut roots = HashMap::<&str, String>::new();
    let mut groups = HashSet::new();
    let mut file_groups = HashMap::new();
    for f in &m.files {
        let (g, _) = group(&f.entry).context("Invalid source group")?;
        groups.insert(g);
        file_groups.insert(f.id, f);
    }
    let locations = m.assets.iter().filter_map(|a| {
        a.location.as_ref().map(|p| match p {
            Location::File(p) | Location::Directory(p) | Location::Material(p) => p.as_str(),
        })
    });
    for p in locations {
        if let Some((g, _)) = group(p) {
            groups.insert(g);
        }
    }
    for g in groups {
        let path = portable(&format!("files/{g}"));
        let id = Uuid::new_v4().to_string();
        // Snapshot roots are read by file/preview endpoints but never scanned.
        sqlx::query("INSERT INTO scan_roots(id,path,name,recursive,enabled,status) VALUES(?,?,?,0,0,'snapshot')")
            .bind(&id).bind(path).bind(format!("Catalog share · {g}")).execute(&mut *db).await?;
        roots.insert(g, id);
    }
    let mut fallback_roots = HashMap::new();
    for f in &m.asset_files {
        fallback_roots
            .entry(f.asset)
            .or_insert(&file_groups[&f.file].entry);
    }
    let mut asset_ids = HashMap::new();
    for a in &m.assets {
        let location = a.location.as_ref().map(|p| match p {
            Location::File(p) | Location::Directory(p) | Location::Material(p) => p,
        });
        let mut path = location.map(|p| portable(p)).unwrap_or_default();
        let mut metadata = a.metadata.clone();
        let object = metadata.as_object_mut().context("Invalid asset metadata")?;
        for key in LOCAL_KEYS.iter().copied().chain(["model_thumbnail"]) {
            object.remove(key);
        }
        if let Some(g) = location
            .or_else(|| fallback_roots.get(&a.id).copied())
            .and_then(|p| group(p))
            .and_then(|(g, _)| roots.get(g))
        {
            object.insert("root_id".into(), json!(g));
        }
        for (key, value) in [
            ("project_file", &a.project_file),
            ("project_path", &a.project_path),
            ("unity_target", &a.unity_target),
        ] {
            if let Some(p) = value {
                object.insert(key.into(), json!(portable(p)));
            }
        }
        if matches!(a.location, Some(Location::Material(_))) {
            object.insert(
                "directory".into(),
                json!(local_path(
                    Path::new(&path)
                        .parent()
                        .context("Invalid material location")?
                )),
            );
            path = format!("pbr:{path}");
        }
        let id:i64 = sqlx::query_scalar("INSERT INTO assets(name,kind,description,path,format,size_bytes,rating,favorite,metadata,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?) RETURNING id")
            .bind(&a.name).bind(&a.kind).bind(&a.description).bind(path).bind(&a.format).bind(a.size_bytes).bind(a.rating).bind(a.favorite).bind(metadata.to_string())
            .bind(&a.created_at).bind(&a.updated_at).fetch_one(&mut *db).await?;
        asset_ids.insert(a.id, id);
    }
    for &(c, a) in &m.memberships {
        sqlx::query("INSERT INTO collection_members VALUES(?,?)")
            .bind(collection_ids[&c])
            .bind(asset_ids[&a])
            .execute(&mut *db)
            .await?;
    }
    for (a, tag, origin) in &m.asset_tags {
        sqlx::query("INSERT INTO asset_tags VALUES(?,?,?)")
            .bind(asset_ids[a])
            .bind(&plan.tags[tag].definition.name)
            .bind(origin)
            .execute(&mut *db)
            .await?;
    }
    for (c, tag) in &m.collection_tags {
        sqlx::query("INSERT INTO collection_tags VALUES(?,?)")
            .bind(collection_ids[c])
            .bind(&plan.tags[tag].definition.name)
            .execute(&mut *db)
            .await?;
    }
    for (a, b, kind, origin) in &m.relations {
        sqlx::query("INSERT INTO relations VALUES(?,?,?,?)")
            .bind(asset_ids[a])
            .bind(asset_ids[b])
            .bind(kind)
            .bind(origin)
            .execute(&mut *db)
            .await?;
    }
    let mut file_stats = HashMap::new();
    for f in &m.asset_files {
        let file = file_groups[&f.file];
        let (g, relative) = group(&file.entry).context("Invalid source group")?;
        let modified = if let Some(time) = file_stats.get(&f.file) {
            *time
        } else {
            let time = crate::indexer::file_modified(
                &tokio::fs::metadata(destination.join(&file.entry)).await?,
            );
            file_stats.insert(f.file, time);
            time
        };
        sqlx::query("INSERT INTO asset_files(asset_id,root_id,relative_path,role,size_bytes,modified_at,checksum) VALUES(?,?,?,?,?,?,?)")
            .bind(asset_ids[&f.asset]).bind(&roots[g]).bind(relative).bind(&f.role).bind(file.size as i64).bind(modified).bind(&file.checksum).execute(&mut *db).await?;
    }
    for a in &m.assets {
        let aid = asset_ids[&a.id];
        if a.kind == "model" {
            crate::model_glb::enqueue_new(db, aid).await?;
        }
        if let Some(preview) = &a.preview {
            let url = match preview {
                Preview::External(url) => url.clone(),
                Preview::Thumbnail(id) => format!("/api/assets/{}/thumbnail", asset_ids[id]),
            };
            sqlx::query("UPDATE assets SET preview_url=? WHERE id=?")
                .bind(url)
                .bind(aid)
                .execute(&mut *db)
                .await?;
        }
        if let Some(license) = &a.license {
            sqlx::query("INSERT INTO asset_licenses VALUES(?,?)")
                .bind(aid)
                .bind(license.encoded(true)?)
                .execute(&mut *db)
                .await?;
        }
        if let Some(c) = a.license_source {
            sqlx::query("INSERT INTO license_sources VALUES(?,?)")
                .bind(aid)
                .bind(collection_ids[&c])
                .execute(&mut *db)
                .await?;
        }
        for (ordinal, path, kind, size, compressed) in &a.archive_members {
            sqlx::query("INSERT INTO archive_members VALUES(?,?,?,?,?,?)")
                .bind(aid)
                .bind(ordinal)
                .bind(path)
                .bind(kind)
                .bind(size)
                .bind(compressed)
                .execute(&mut *db)
                .await?;
        }
    }
    Ok(json!({"collection_ids":ids,"counts":m.counts()}))
}
