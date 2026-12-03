use super::*;
use uuid::Uuid;

#[tokio::test]
async fn opens_name_based_memberships_and_keeps_the_empty_collection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v1.sqlite3");
    let old = Store::open(&path).await.unwrap();
    // Keep the shared catalog tables, but use the known early-v1 collection and archive layout.
    sqlx::raw_sql("DROP VIEW asset_detail; DROP VIEW collection_summary; DROP VIEW project_members;
        DROP VIEW active_assets; DROP VIEW active_collections;
        DROP TABLE asset_trash; DROP TABLE collection_trash; DROP TABLE index_exclusions; DROP TABLE purge_journal;
        DROP TRIGGER clear_license_source; DROP TABLE asset_licenses; DROP TABLE collection_licenses; DROP TABLE license_sources;
        DROP TABLE collection_members; DROP TABLE collection_tags; DROP TABLE collection_covers; DROP TABLE collections;
        DROP TABLE archive_members; PRAGMA user_version=1;
        INSERT INTO assets(id,name,kind,rating,favorite) VALUES(7,'boat','model',4,1),(8,'lamp','model',0,0);
        CREATE TABLE asset_collections(asset_id INTEGER NOT NULL,name TEXT NOT NULL COLLATE NOCASE,PRIMARY KEY(asset_id,name));
        CREATE VIEW asset_detail AS SELECT a.*, (SELECT json_group_array(name) FROM asset_collections WHERE asset_id=a.id) AS collection_list FROM assets a;
        INSERT INTO asset_collections VALUES(7,'Harbor'),(8,'harbor'),(8,'Lighting');")
        .execute(&old.pool).await.unwrap();
    let snapshot = dir.path().join("v1-backup.sqlite3");
    old.backup(&snapshot).await.unwrap();
    old.pool.close().await;

    let store = Store::open(&path).await.unwrap();
    let all = store.collections(&Default::default()).await.unwrap();
    assert_eq!(
        all.iter()
            .map(|c| (c.name.as_str(), c.count))
            .collect::<Vec<_>>(),
        [("Harbor", 2), ("Lighting", 1)]
    );
    let boat = store.get(7).await.unwrap();
    assert_eq!((boat.rating, boat.favorite), (4, true));
    assert_eq!(boat.collections, ["Harbor"]);
    let search = store
        .search(SearchQuery {
            q: "collection:Harbor".into(),
            collection_id: Some(all[1].id),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(search.items.iter().map(|a| a.id).collect::<Vec<_>>(), [8]);
    store
        .batch_edit(BatchEdit {
            ids: vec![7, 8],
            remove_collections: vec!["harbor".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    store.pool.close().await;
    let reopened = Store::open(&path).await.unwrap();
    assert_eq!(
        reopened.collection(all[0].id).await.unwrap().summary.count,
        0
    );
    assert_eq!(reopened.get(8).await.unwrap().collections, ["Lighting"]);
    reopened.restore(&snapshot).await.unwrap();
    assert_eq!(
        reopened.get(8).await.unwrap().collections,
        ["Harbor", "Lighting"]
    );
    reopened.pool.close().await;
}

#[tokio::test]
async fn catalog_roundtrip_keeps_tags_ratings_and_search_index() {
    let dir = std::env::temp_dir().join(format!("catalog-test-{}", Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("catalog.db");
    let store = Store::open(&path).await.unwrap();
    let first: i64 = sqlx::query_scalar(
        "INSERT INTO assets(name,kind) VALUES('River stone','model') RETURNING id",
    )
    .fetch_one(&store.pool)
    .await
    .unwrap();
    let second:i64=sqlx::query_scalar("INSERT INTO assets(name,description,kind) VALUES('Granite','river stone','texture') RETURNING id")
        .fetch_one(&store.pool).await.unwrap();
    let a = store
        .update(
            first,
            AssetPatch {
                tags: Some(vec!["biome:forest/rocks".into()]),
                rating: Some(4),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let b = store.get(second).await.unwrap();
    assert!(json!(b)["rating"].is_null());
    let ranked = store
        .search(SearchQuery {
            q: "river".into(),
            sort: "relevance".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(ranked.items[0].id, a.id);
    let filter = SearchQuery {
        q: "tag:forest AND rating:>=4".into(),
        ..Default::default()
    };
    assert_eq!(store.search(filter.clone()).await.unwrap().total, 1);
    sqlx::query(
        "INSERT INTO asset_tags(asset_id,tag,origin) VALUES(?,'biome:forest/rocks','auto')",
    )
    .bind(a.id)
    .execute(&store.pool)
    .await
    .unwrap();
    store
        .patch_tag(
            "biome:forest/rocks",
            Some("theme:terrain/stone"),
            Some("#fff"),
            None,
            Some(&["granite rocks".into()]),
        )
        .await
        .unwrap();
    store
        .update(
            a.id,
            AssetPatch {
                rating_comment: Some("Keep for demo".into()),
                tags: Some(vec!["granite rocks".into()]),
                legacy_license: Some("CC0".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let tag_query = SearchQuery {
        q: r#"tag:"granite rocks" license:CC0"#.into(),
        ..Default::default()
    };
    let result = store.search(tag_query.clone()).await.unwrap();
    assert_eq!(result.total, 1);
    assert_eq!(result.items[0].tag_origins["theme:terrain/stone"].len(), 2);
    let failure = store
        .batch_edit(BatchEdit {
            ids: vec![a.id, -1],
            rating: Some(1),
            ..Default::default()
        })
        .await;
    assert!(matches!(failure, Err(Error::NotFound)));
    assert_eq!(store.get(a.id).await.unwrap().rating, 4);
    let saved = store
        .save_query("Stone kit", tag_query.clone())
        .await
        .unwrap();
    let backup = dir.join("snapshot.sqlite");
    store.backup(&backup).await.unwrap();
    store.delete(a.id).await.unwrap();
    store.delete_query(saved.id).await.unwrap();
    store.restore(&backup).await.unwrap();
    assert_eq!(store.search(tag_query).await.unwrap().items[0].id, a.id);
    assert_eq!(
        store
            .search(SearchQuery {
                q: "terrain".into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .total,
        1
    );
    assert_eq!(store.saved_queries().await.unwrap()[0].id, saved.id);
    store.pool.close().await;
    std::fs::remove_dir_all(&dir).unwrap();
}
