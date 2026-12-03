# Catalog Trash

Trash is a recoverable catalog state, not a filesystem recycle bin. Moving a record hides it from ordinary asset and collection views, edits, search, counts, file and cover routes, downloads, metadata exports, and MCP browsing. It keeps IDs, memberships, covers, annotations, and licenses. No originals move or disappear when a record enters Trash.

## Move and restore

- Moving collections also moves their active exclusive members. Exclusivity is computed against all existing memberships before the batch, including memberships in collections already in Trash or being moved in the same batch. A member shared by multiple collections stays active even if all those collections go to Trash together.
- An asset moved explicitly is independent, even when it appears in the same request as one of its collections. Restoring a collection restores only assets still in Trash because of that collection. An asset can also be restored on its own. A restored record keeps its ID.
- The ordinary asset and collection `DELETE` routes move records to Trash. A repeated delete is not a permanent-delete shortcut.

## Permanent deletion

Use **回收站** in the browser to restore or permanently delete a record. Generate and review a preview before confirming. Purging a collection deletes its record, memberships and stored cover copies; it does not purge member records or their files. Assets still in Trash lose that collection as a restore cause and can be restored independently. If a surviving asset inherited its license from that collection, the effective license becomes an asset override.

An asset purge removes eligible, unshared managed files and generated artifacts. **Indexed originals are kept by default.** Deleting an indexed original requires explicit opt-in after reviewing its path. Files shared with any unpurged record (even another record in Trash), uncertain file ownership, databases, backups, redirects, hard links and directories are protected. A file already absent needs no unlink. Physical deletion is enabled for local Windows paths and Linux files on ext-family, XFS, Btrfs, and tmpfs filesystems. Linux verifies the entry after moving it to a private directory on the same filesystem; it does not follow symlinks. Unsupported locations, including WSL Windows-drive mounts, retain physical files. Purge never removes directory trees or empties Trash automatically.

A stale preview must be regenerated. If deletion stops after starting to unlink files, the catalog records remain in Trash and the pending action can be retried there. The retry cannot expand the approved file set and needs a new preview. Restore of affected records and changes to indexed paths are blocked while that action is pending. On Linux, if a crash or a failed rollback leaves a `.asset-atlas-purge-*` directory beside the original, the retry reports its path and stops. Inspect that directory, restore any retained file without overwriting a replacement, remove the empty directory, and generate a new preview. A catalog backup includes Trash state, not the underlying files. Restoring a database is not a way to undo physical deletion.

## HTTP

The following requests take a selection object, e.g. `{"assets":[12],"collections":[42]}`. At least one ID is required. Move requires every selected record to be active; restore and purge require every record to be in Trash. IDs may be in any order.

| Method and path | Behavior |
| --- | --- |
| `GET /api/trash` | Returns `items` with `kind`, `id`, `name`, `moved_at`, and nullable collection `cause`. `pending` is null or contains the `selection` to retry. |
| `POST /api/trash/move` | Atomically moves the selection and eligible exclusive members. |
| `POST /api/trash/restore` | Restores the selection and any assets still linked by the restore cause. |
| `POST /api/trash/purge/preview` | Returns a token, `cover_count`, and the evaluated paths (`managed`, `indexed`, `protected`, or `missing`), with reasons. On retry it also identifies the original indexed-file choice. |
| `POST /api/trash/purge` | Takes `selection`, `token`, and optional `include_indexed_originals` (default `false`). Revalidates before unlinking; a stale plan returns `409` and requires another preview. It does not accept paths. |
