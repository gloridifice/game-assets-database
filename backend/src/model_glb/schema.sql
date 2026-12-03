CREATE TABLE IF NOT EXISTS model_glb_derivatives (
    asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    state TEXT NOT NULL DEFAULT 'pending' CHECK(state IN ('pending','running','ready','failed')),
    revision TEXT,
    inputs TEXT NOT NULL DEFAULT '[]',
    file_key TEXT,
    checksum TEXT,
    size_bytes INTEGER,
    error TEXT
);
CREATE INDEX IF NOT EXISTS model_glb_queue ON model_glb_derivatives(state,asset_id);
