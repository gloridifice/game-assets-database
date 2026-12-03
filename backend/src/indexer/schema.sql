CREATE TABLE IF NOT EXISTS scan_roots (
    id TEXT PRIMARY KEY, path TEXT UNIQUE NOT NULL, name TEXT NOT NULL,
    recursive INTEGER NOT NULL DEFAULT 1, enabled INTEGER NOT NULL DEFAULT 1,
    ignores TEXT NOT NULL DEFAULT '[]', last_scan INTEGER, signature TEXT NOT NULL DEFAULT '',
    last_job TEXT, status TEXT NOT NULL DEFAULT 'idle', single_file INTEGER NOT NULL DEFAULT 0
);
-- A manifest source has a separate identity from a recursive scan of the same directory.
-- scan_roots.path is its registration key; the view exposes the real file base to readers.
CREATE TABLE IF NOT EXISTS package_sources (
    root_id TEXT PRIMARY KEY REFERENCES scan_roots(id) ON DELETE CASCADE,
    directory TEXT NOT NULL,
    files TEXT NOT NULL CHECK(json_valid(files) AND json_type(files)='array')
);
CREATE VIEW IF NOT EXISTS index_sources AS
    SELECT r.id, coalesce(p.directory,r.path) AS path, r.name, r.recursive, r.enabled,
           r.ignores, r.last_scan, r.signature, r.last_job, r.status, r.single_file,
           p.files AS package_files FROM scan_roots r LEFT JOIN package_sources p ON p.root_id=r.id;
CREATE TABLE IF NOT EXISTS scan_jobs (
    id TEXT PRIMARY KEY, root_id TEXT NOT NULL REFERENCES scan_roots(id) ON DELETE CASCADE,
    status TEXT NOT NULL, started INTEGER NOT NULL, finished INTEGER,
    scanned INTEGER NOT NULL DEFAULT 0, added INTEGER NOT NULL DEFAULT 0,
    updated INTEGER NOT NULL DEFAULT 0, skipped INTEGER NOT NULL DEFAULT 0,
    missing INTEGER NOT NULL DEFAULT 0, errors TEXT NOT NULL DEFAULT '[]'
);
CREATE UNIQUE INDEX IF NOT EXISTS one_scan_per_root ON scan_jobs(root_id) WHERE status IN ('queued','running');
CREATE TABLE IF NOT EXISTS asset_files (
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    root_id TEXT NOT NULL REFERENCES scan_roots(id) ON DELETE CASCADE,
    relative_path TEXT NOT NULL, role TEXT NOT NULL, size_bytes INTEGER NOT NULL,
    modified_at INTEGER NOT NULL, checksum TEXT NOT NULL DEFAULT '', missing INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (asset_id,root_id,relative_path,role)
);
CREATE INDEX IF NOT EXISTS indexed_file_path ON asset_files(root_id,relative_path,role);
CREATE INDEX IF NOT EXISTS indexed_file_hash ON asset_files(checksum) WHERE role='primary';
CREATE TABLE IF NOT EXISTS model_thumbnails (
    asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    revision TEXT NOT NULL, status TEXT NOT NULL, error TEXT, attempted INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS scan_refs (
    source_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE, path TEXT NOT NULL, kind TEXT NOT NULL,
    PRIMARY KEY(source_id,path,kind)
);
CREATE INDEX IF NOT EXISTS scan_refs_target ON scan_refs(path);
CREATE TABLE IF NOT EXISTS relations (
    source_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    target_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    kind TEXT NOT NULL, origin TEXT NOT NULL,
    PRIMARY KEY(source_id,target_id,kind,origin)
);
CREATE INDEX IF NOT EXISTS asset_relations_target ON relations(target_id);
CREATE TABLE IF NOT EXISTS archive_members (
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL, path TEXT NOT NULL, kind TEXT NOT NULL,
    size_bytes INTEGER NOT NULL, compressed_bytes INTEGER NOT NULL,
    PRIMARY KEY(asset_id,ordinal)
);
CREATE INDEX IF NOT EXISTS unity_guid_lookup ON assets(json_extract(metadata,'$.unity_guid'),json_extract(metadata,'$.project_file')) WHERE format='meta';
CREATE VIEW IF NOT EXISTS project_members AS
    SELECT source_id AS project_id,target_id AS asset_id FROM relations
    WHERE kind='contains' AND source_id IN (SELECT id FROM active_assets) AND target_id IN (SELECT id FROM active_assets)
    UNION SELECT target_id,source_id FROM relations
    WHERE kind='belongs_to_project' AND source_id IN (SELECT id FROM active_assets) AND target_id IN (SELECT id FROM active_assets);
