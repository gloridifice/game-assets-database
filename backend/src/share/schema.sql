CREATE TABLE IF NOT EXISTS share_jobs (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    filename TEXT NOT NULL,
    size INTEGER,
    offset INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at INTEGER NOT NULL DEFAULT (unixepoch()),
    expires_at INTEGER,
    done INTEGER NOT NULL DEFAULT 0,
    total INTEGER,
    unit TEXT,
    preview TEXT,
    preview_revision TEXT,
    result TEXT,
    error TEXT
);
CREATE TABLE IF NOT EXISTS share_receipts (
    package_id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL UNIQUE,
    result TEXT NOT NULL
);
