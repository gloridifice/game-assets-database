<!-- doco:lifecycle v=1 created-at=2026-12-03T03:35:00Z completed-at=- archived-at=- -->
# Whole-catalog ZIP sharing

## Purpose

Asset Atlas can download one asset or collection, export metadata, and back up SQLite. None of those operations gives another Asset Atlas installation a copy of the active catalog, including its original files, that it can import alongside its own data. Add a share ZIP that works without access to the sender's instance or filesystem.

## Scope and acceptance

- Web exports all active collections (including empty ones) and all active assets (including uncollected ones) in one ZIP. It preserves asset fields, tags and aliases, ordered collection covers, license attribution, external URLs, original files and their roles, memberships, and asset/project relationships. It omits Trash and links to trashed objects, local settings, scan configuration, saved searches, caches and credentials. This project has no standalone author or list records; it shares stored attribution and collection membership, not new data models. Sharing does not transfer a local purchase grant.
- Web and write-enabled MCP import the same format. After upload, they show counts and conflict handling; nothing is added until explicitly confirmed. Import creates new assets and collections with local IDs, renames colliding collection names, and reuses an identical tag or copies it under a new name when necessary. Package relationships follow the copies. Nothing already present is overwritten. A successfully imported package is reported as already imported on retry, even after its upload expires; a new export imports as another copy.
- Export, validation and confirmed import run in the background. The Web task list survives refresh, and MCP can look up import tasks by ID. After a server restart, work resumes with the same ID at a safe stage; waiting imports are not confirmed automatically and committed imports are not replayed.
- Web and MCP upload ZIP bytes over HTTP, resuming from the server's persisted offset. A reopened browser can reselect the ZIP to resume; it does not upload while closed. Web downloads a completed ZIP using HTTP Range. Completed exports and unconfirmed imports expire after 24 hours by default; cleanup does not remove imported assets or originals.
- Corrupt or incompatible packages and missing files give actionable errors. Failed import must not leave partial catalog records or originals. Verify the round trip in two isolated catalogs and exercise duplicate imports, conflicts, interruption and restart.

Not a backup, restore, instance migration, sync, or update-in-place feature. Existing collection packages, JSON/CSV metadata export, backups and asset downloads stay separate. MCP does not export a whole-catalog ZIP.

## Result
Pending — not completed.
