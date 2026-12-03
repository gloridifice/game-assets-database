use super::*;
use crate::store::AssetPatch;
use std::fs;
use std::io::Write;

#[tokio::test]
async fn indexes_package_directory_and_text_unity_references() -> Result<()> {
    let workspace = tempfile::tempdir_in(std::env::current_exe()?.parent().unwrap())?;
    let files = workspace.path().join("UnityDemo");
    let data = workspace.path().join("data");
    fs::create_dir_all(files.join("ProjectSettings"))?;
    fs::create_dir_all(files.join("Assets"))?;
    fs::create_dir(&data)?;
    fs::write(
        files.join("ProjectSettings/ProjectVersion.txt"),
        "m_EditorVersion: 2022.3",
    )?;
    let guid = "14ac1234567890123456789012345678";
    let material = files.join("Assets/Wood.mat");
    fs::write(&material, "%YAML 1.1\n--- !u!21\nMaterial: {}")?;
    fs::write(
        files.join("Assets/Wood.mat.meta"),
        format!("fileFormatVersion: 2\nguid: {guid}"),
    )?;
    let prefab = files.join("Assets/Dock.prefab");
    fs::write(
        &prefab,
        format!("%YAML 1.1\n--- !u!23\nm_Material: {{fileID: 123, guid: {guid}, type: 2}}"),
    )?;
    let package = files.join("Export.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&package)?);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file("textures/wood.png", options)?;
    writer.write_all(b"asset")?;
    writer.start_file("models/dock.glb", options)?;
    writer.write_all(b"model")?;
    writer.finish()?;
    let store = Store::open(&data.join("catalog.sqlite3")).await?;
    let index = Indexer::open(store.clone(), data)?;
    index.import_path(&files, &[], None).await?;
    let find = |p: &Path| local_path(&p.canonicalize().unwrap());
    let pack = store.find_by_path(&find(&package)).await?.unwrap();
    let listed = index.package_entries(pack.id, "WOOD", 0, 10).await?;
    assert_eq!(pack.metadata["archive_files"], 2);
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["items"][0]["kind"], "texture");
    assert_eq!(listed["items"][0]["size_bytes"], 5);
    let prefab = store.find_by_path(&find(&prefab)).await?.unwrap();
    let mat = store.find_by_path(&find(&material)).await?.unwrap();
    assert!(
        index
            .relations(prefab.id)
            .await?
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["target_id"] == mat.id && r["kind"] == "depends_on")
    );
    store.pool.close().await;
    Ok(())
}

#[tokio::test]
async fn project_files_preview_rescan_move_and_missing() -> Result<()> {
    let temp = std::env::current_exe()?
        .parent()
        .unwrap()
        .join(format!("game-database-test-{}", Uuid::new_v4()));
    let files = temp.join("assets");
    let data = temp.join("data");
    fs::create_dir_all(files.join("models/.previews"))?;
    fs::create_dir(&data)?;
    fs::write(
        files.join("project.godot"),
        "[application]\nconfig/name=\"Harbor\"",
    )?;
    fs::write(
        files.join("models/bay.gltf"),
        r#"{"asset":{"version":"2.0"},"images":[{"uri":"../bay_albedo.png"}],"buffers":[{"uri":"../bay.bin","byteLength":4}]}"#,
    )?;
    fs::write(files.join("bay.bin"), b"demo")?;
    let texture = files.join("bay_albedo.png");
    image::RgbaImage::new(48, 24).save(&texture)?;
    image::RgbaImage::new(24, 24).save(files.join("bay_normal.png"))?;
    image::RgbaImage::new(12, 12).save(files.join("models/.previews/bay.png"))?;
    let store = Store::open(&data.join("catalog.sqlite3")).await?;
    let index = Indexer::open(store.clone(), data)?;
    let imported = index.import_path(&files, &[], None).await?;
    assert_eq!(imported["imported"], 5);
    let get = |name: &str| local_path(&files.join(name).canonicalize().unwrap());
    let model = store.find_by_path(&get("models/bay.gltf")).await?.unwrap();
    let project = store.find_by_path(&get("project.godot")).await?.unwrap();
    assert_eq!(project.name, "Harbor");
    assert_eq!(index.project_assets(project.id, 0, 100).await?["total"], 5);
    assert_eq!(index.files(model.id).await?.as_array().unwrap().len(), 3);
    assert!(
        index
            .file_path(model.id, Some("../bay.bin"))
            .await?
            .ends_with("bay.bin")
    );
    assert!(
        index
            .file_path(model.id, Some("../data/catalog.sqlite3"))
            .await
            .is_err()
    );
    assert!(
        index
            .thumbnail(&model.id.to_string())
            .await?
            .unwrap()
            .ends_with(".previews/bay.png")
    );
    let tex = store.find_by_path(&get("bay_albedo.png")).await?.unwrap();
    assert_eq!(tex.metadata["width"], 48);
    index.add_relation(model.id, tex.id, "variant_of").await?;
    let thumb = index.thumbnail(&tex.id.to_string()).await?.unwrap();
    assert!(thumb.is_file());
    store
        .update(
            tex.id,
            AssetPatch {
                rating: Some(4),
                tags: Some(vec!["Theme/Coast".into()]),
                ..Default::default()
            },
        )
        .await?;
    let unchanged = index.import_path(&files, &[], None).await?;
    assert_eq!(unchanged["skipped"], 5);
    fs::rename(&texture, files.join("coast.png"))?;
    index.import_path(&files, &[], None).await?;
    let moved = store.find_by_path(&get("coast.png")).await?.unwrap();
    assert_eq!(moved.id, tex.id);
    assert_eq!(moved.rating, 4);
    assert_eq!(moved.tags, ["Theme/Coast"]);
    assert!(
        index
            .relations(model.id)
            .await?
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "variant_of" && r["origin"] == "manual")
    );
    fs::remove_file(files.join("coast.png"))?;
    index.import_path(&files, &[], None).await?;
    assert_eq!(store.get(tex.id).await?.metadata["status"], "missing");
    let replacement = files.join("replacement.png");
    image::RgbaImage::new(50, 25).save(&replacement)?;
    let relinked = index.relink(tex.id, &replacement).await?;
    assert_eq!(relinked["metadata"]["width"], 50);
    assert_eq!(relinked["rating"], 4);
    assert_eq!(relinked["metadata"]["status"], "available");
    assert_eq!(
        store
            .find_by_path(&get("replacement.png"))
            .await?
            .unwrap()
            .id,
        tex.id
    );
    index
        .remove_relation(model.id, tex.id, "variant_of")
        .await?;
    assert!(
        !index
            .relations(model.id)
            .await?
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "variant_of")
    );
    store.pool.close().await;
    fs::remove_dir_all(temp)?;
    Ok(())
}
