use super::*;

#[tokio::test]
async fn batch_trash_restores_only_exclusive_cause_and_persists_through_backup() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(&dir.path().join("catalog.sqlite3")).await?;
    sqlx::raw_sql("INSERT INTO collections(id,name) VALUES (10,'North'),(20,'South');
        INSERT INTO assets(id,name,kind,favorite) VALUES (1,'Beacon exclusive','model',1),
          (2,'Beacon shared','model',1),(3,'Beacon separately selected','model',1),(4,'Beacon previously moved','model',1);
        INSERT INTO collection_members VALUES (10,1),(10,2),(20,2),(10,3),(10,4);").execute(&store.pool).await?;
    let query = SearchQuery {
        q: "beacon".into(),
        sort: "relevance".into(),
        page_size: 1,
        ..Default::default()
    };
    store.delete(4).await?;
    for (collections, previously_hidden) in [
        (vec![10, 20], false),
        (vec![20, 10], false),
        (vec![10], true),
    ] {
        if previously_hidden {
            store.delete_collection(20).await?;
        }
        let both = TrashSelection {
            assets: vec![3],
            collections,
        };
        store.move_to_trash(both).await?;
        let hits = store.search(query.clone()).await?;
        assert_eq!((hits.total, hits.items[0].id), (1, 2));
        assert_eq!(store.stats().await?.favorites, 1);
        assert!(store.get(2).await?.collections.is_empty());
        let snapshot = dir
            .path()
            .join(format!("snapshot-{}.sqlite3", uuid::Uuid::new_v4()));
        store.backup(&snapshot).await?;
        let north = TrashSelection {
            collections: vec![10],
            ..Default::default()
        };
        store.restore_trash(north.clone()).await?;
        store.restore(&snapshot).await?;
        assert!(matches!(store.get(1).await, Err(Error::NotFound)));
        store.restore_trash(north).await?;
        assert_eq!(store.get(1).await?.collections, ["North"]);
        assert_eq!(store.collection(10).await?.summary.count, 2);
        for id in [3, 4] {
            assert!(matches!(store.get(id).await, Err(Error::NotFound)));
        }
        store
            .restore_trash(TrashSelection {
                assets: vec![3],
                collections: vec![20],
            })
            .await?;
        assert_eq!(store.get(2).await?.collections, ["North", "South"]);
        assert_eq!(store.search(query.clone()).await?.total, 3);
    }
    Ok(())
}
