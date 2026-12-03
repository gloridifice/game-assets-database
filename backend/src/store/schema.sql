CREATE TABLE IF NOT EXISTS assets (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL COLLATE NOCASE,
    kind TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    path TEXT NOT NULL DEFAULT '',
    format TEXT NOT NULL DEFAULT '',
    size_bytes INTEGER NOT NULL DEFAULT 0,
    preview_url TEXT,
    rating INTEGER NOT NULL DEFAULT 0 CHECK(rating BETWEEN 0 AND 5),
    favorite INTEGER NOT NULL DEFAULT 0,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(metadata)),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS asset_paths ON assets(path) WHERE path <> '';
CREATE INDEX IF NOT EXISTS asset_kinds ON assets(kind);
CREATE INDEX IF NOT EXISTS asset_updated ON assets(updated_at DESC,id DESC);
CREATE TABLE IF NOT EXISTS tags (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    color TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS tag_aliases (
    alias TEXT PRIMARY KEY COLLATE NOCASE,
    tag TEXT NOT NULL COLLATE NOCASE REFERENCES tags(name) ON UPDATE CASCADE ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS asset_tags (
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    tag TEXT NOT NULL COLLATE NOCASE REFERENCES tags(name) ON UPDATE CASCADE ON DELETE CASCADE,
    origin TEXT NOT NULL DEFAULT 'manual',
    PRIMARY KEY(asset_id,tag,origin)
);
CREATE INDEX IF NOT EXISTS tagged_assets ON asset_tags(tag,asset_id);
CREATE TABLE IF NOT EXISTS collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE IF NOT EXISTS collection_members (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    PRIMARY KEY(collection_id,asset_id)
);
CREATE INDEX IF NOT EXISTS member_collections ON collection_members(asset_id,collection_id);
CREATE TABLE IF NOT EXISTS collection_tags (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    tag TEXT NOT NULL COLLATE NOCASE REFERENCES tags(name) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY(collection_id,tag)
);
CREATE INDEX IF NOT EXISTS tagged_collections ON collection_tags(tag,collection_id);
CREATE TABLE IF NOT EXISTS collection_covers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    image BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS ordered_covers ON collection_covers(collection_id,position,id);
CREATE TABLE IF NOT EXISTS collection_licenses (
    collection_id INTEGER PRIMARY KEY REFERENCES collections(id) ON DELETE CASCADE,
    license TEXT NOT NULL CHECK(json_valid(license))
);
CREATE TABLE IF NOT EXISTS asset_licenses (
    asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    license TEXT NOT NULL CHECK(json_valid(license))
);
CREATE TABLE IF NOT EXISTS license_sources (
    asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE, collection_id INTEGER,
    FOREIGN KEY(collection_id,asset_id) REFERENCES collection_members(collection_id,asset_id) ON DELETE CASCADE
);
-- Remember an explicitly cleared/lost source; a later package must not silently replace it.
CREATE TRIGGER IF NOT EXISTS clear_license_source BEFORE DELETE ON collection_members BEGIN
    UPDATE license_sources SET collection_id=NULL WHERE asset_id=old.asset_id AND collection_id=old.collection_id;
END;
CREATE TABLE IF NOT EXISTS collection_trash (
    collection_id INTEGER PRIMARY KEY REFERENCES collections(id) ON DELETE CASCADE,
    generation TEXT NOT NULL DEFAULT (lower(hex(randomblob(16)))),
    moved_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
CREATE TABLE IF NOT EXISTS asset_trash (
    asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    generation TEXT NOT NULL DEFAULT (lower(hex(randomblob(16)))),
    moved_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    cause INTEGER REFERENCES collections(id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS asset_trash_cause ON asset_trash(cause);
CREATE TABLE IF NOT EXISTS index_exclusions (
    path TEXT PRIMARY KEY NOT NULL
);
CREATE TABLE IF NOT EXISTS purge_journal (
    id INTEGER PRIMARY KEY CHECK(id=1),
    selection TEXT NOT NULL,
    plan TEXT NOT NULL
);
CREATE VIEW IF NOT EXISTS active_assets AS
    SELECT * FROM assets WHERE id NOT IN (SELECT asset_id FROM asset_trash);
CREATE VIEW IF NOT EXISTS active_collections AS
    SELECT * FROM collections WHERE id NOT IN (SELECT collection_id FROM collection_trash);
CREATE VIEW IF NOT EXISTS collection_summary AS
SELECT c.id,c.name,(SELECT license FROM collection_licenses WHERE collection_id=c.id) AS license,
    (SELECT count(*) FROM collection_members m JOIN active_assets a ON a.id=m.asset_id WHERE m.collection_id=c.id) AS count,
    (SELECT count(*) FROM collection_covers WHERE collection_id=c.id) AS cover_count,
    (SELECT id FROM collection_covers WHERE collection_id=c.id ORDER BY position,id LIMIT 1) AS primary_cover_id,
    (SELECT json_group_array(name) FROM (SELECT t.name FROM collection_tags ct JOIN tags t ON t.name=ct.tag
        WHERE ct.collection_id=c.id ORDER BY t.name)) AS tag_list
FROM active_collections c;
CREATE TABLE IF NOT EXISTS saved_queries (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    query TEXT NOT NULL
);
CREATE VIRTUAL TABLE IF NOT EXISTS asset_fts USING fts5(name,description,path,tags,tokenize='unicode61');
CREATE TRIGGER IF NOT EXISTS asset_fts_insert AFTER INSERT ON assets BEGIN
    INSERT INTO asset_fts(rowid,name,description,path,tags) VALUES(new.id,new.name,new.description,new.path,'');
END;
CREATE TRIGGER IF NOT EXISTS asset_fts_update AFTER UPDATE OF name,description,path ON assets BEGIN
    UPDATE asset_fts SET name=new.name,description=new.description,path=new.path WHERE rowid=new.id;
END;
CREATE TRIGGER IF NOT EXISTS asset_fts_delete AFTER DELETE ON assets BEGIN
    DELETE FROM asset_fts WHERE rowid=old.id;
END;
CREATE TRIGGER IF NOT EXISTS asset_fts_tag_insert AFTER INSERT ON asset_tags BEGIN
    UPDATE asset_fts SET tags=(SELECT group_concat(tag,' ') FROM asset_tags WHERE asset_id=new.asset_id) WHERE rowid=new.asset_id;
END;
CREATE TRIGGER IF NOT EXISTS asset_fts_tag_delete AFTER DELETE ON asset_tags BEGIN
    UPDATE asset_fts SET tags=(SELECT group_concat(tag,' ') FROM asset_tags WHERE asset_id=old.asset_id) WHERE rowid=old.asset_id;
END;
CREATE TRIGGER IF NOT EXISTS asset_fts_tag_update AFTER UPDATE OF tag ON asset_tags BEGIN
    UPDATE asset_fts SET tags=(SELECT group_concat(tag,' ') FROM asset_tags WHERE asset_id=new.asset_id) WHERE rowid=new.asset_id;
END;
CREATE TRIGGER IF NOT EXISTS hide_asset_fts AFTER INSERT ON asset_trash BEGIN
    DELETE FROM asset_fts WHERE rowid=new.asset_id;
END;
CREATE TRIGGER IF NOT EXISTS restore_asset_fts AFTER DELETE ON asset_trash BEGIN
    INSERT INTO asset_fts(rowid,name,description,path,tags)
    SELECT id,name,description,path,coalesce((SELECT group_concat(tag,' ') FROM asset_tags WHERE asset_id=id),'')
    FROM assets WHERE id=old.asset_id;
END;
CREATE VIEW IF NOT EXISTS asset_detail AS
SELECT a.id,a.name,a.kind,a.description,a.path,a.format,a.size_bytes,a.preview_url,a.rating,a.favorite,
  CASE WHEN a.kind='project' THEN json_set(a.metadata,'$.asset_count',
    (SELECT count(*) FROM project_members WHERE project_id=a.id)) ELSE a.metadata END AS metadata,
  a.created_at,a.updated_at,coalesce(al.license,cl.license) AS license, al.asset_id IS NULL AS inherit_license,
  source.name AS license_source,
  (SELECT json_group_array(tag) FROM
    (SELECT DISTINCT tag FROM asset_tags WHERE asset_id=a.id ORDER BY tag)) AS tag_list,
  (SELECT json_group_object(tag,json(origins)) FROM
    (SELECT tag,json_group_array(origin) AS origins FROM asset_tags WHERE asset_id=a.id GROUP BY tag)) AS tag_origins,
  (SELECT json_group_array(name) FROM
    (SELECT c.name FROM collection_members m JOIN active_collections c ON c.id=m.collection_id WHERE m.asset_id=a.id ORDER BY c.name)) AS collection_list
FROM active_assets a
LEFT JOIN asset_licenses al ON al.asset_id=a.id
LEFT JOIN license_sources ls ON ls.asset_id=a.id
LEFT JOIN active_collections source ON source.id=ls.collection_id
LEFT JOIN collection_licenses cl ON cl.collection_id=ls.collection_id;
PRAGMA user_version=4;
