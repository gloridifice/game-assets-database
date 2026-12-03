# Target contract: whole-catalog sharing

## Scope and compatibility

This is the planned sharing contract for Asset Atlas, not the format of a Personal Database export. Existing [collection packages](../../../../../specs/collection-packages.md), SQLite backups and metadata exports are unchanged. The share ZIP has its own versioned manifest and is importable without access to the sender.

## Package and import

- Include all active collections and assets, including empty collections and assets in no collection. Preserve asset fields and portable metadata (including names, descriptions, ratings, favorites, attribution and source URLs), tag names, colors, descriptions and aliases, ordered collection covers, collection membership, registered originals and file roles, and active-to-active asset and project relationships. Keep external links as stored text/URLs and do not fetch them. Preserve manually supplied model cover sidecars; regenerate generated thumbnails and GLBs locally.
- Omit trashed objects and references to them, derived caches including any GitHub cache, credentials, saved searches and machine settings, original absolute paths, scan schedules and jobs. Asset Atlas has neither standalone author profiles nor separate collection lists, so there is no author-ID rule or new author/list model. Existing attribution is retained unchanged as text. Preserve asset license overrides and inheritance where the source collection is included. When an active asset inherits from a trashed collection, retain the portable terms as an asset override, with no reference to Trash. A local purchase is never imported as a grant.
- A package has an immutable identity. Another upload of the same share ZIP, including through the other interface, reports `already_imported` after the first successful import. A new export has a new identity and imports separately, never updates a prior copy. Assign new local IDs to assets, collections and covers; remap relationships, even when two collections share one asset. Do not match assets by path, name or content hash against the receiver's catalog.
- Copies use the original collection name if free, otherwise the first available `Name (2)`, `Name (3)`, and so on under the catalog's case-insensitive comparison. Names in Trash also reserve their slot. The global tag vocabulary reuses a tag only if its name and full definition match (color, description and aliases); otherwise create a new tag and remap the package's tag references. Allocate unused names for colliding tags or aliases without editing existing definitions. Preserve imported tag branches when a parent name changes.
- Before confirmation show counts for collections, assets, tags, aliases, covers, original files, memberships and relationships, plus the proposed name changes, tag reuse and license adjustments. Show a failed export if a required registered original is missing or unreadable; do not make a silently incomplete ZIP. Reject a corrupt ZIP, unsupported version, missing required member, invalid path or dangling reference with a usable reason. Neither validation nor failed import adds partial catalog data or publishes files.

## Tasks and transfers

- The Web task list shows export and import state, phase progress, and result/error after refresh. Write-enabled MCP can start, inspect and confirm import tasks, never export one. Both channels upload raw ZIP chunks via HTTP using the same task contract. After every accepted chunk, the service persists the next byte offset. When a chunk request is interrupted, query the offset rather than assuming it arrived; a reopened browser can reselect the same file and continue. A closed browser does not keep uploading.
- When the last byte is recorded, validation proceeds without any client connection. A validated import waits for explicit confirmation of its preview. If conflicts changed after the preview, return to that state with an updated preview; require confirmation again. Confirming schedules the import, not an inline catalog write. Service restarts keep job IDs, resume queued or interrupted work from a safe boundary, preserve unconfirmed previews, and do not replay a successful commit.
- A completed Web export is downloadable with standard HTTP byte ranges. Export ZIPs expire 24 hours after completion; validated packages get 24 hours from the latest preview, and incomplete uploads get 24 idle hours. Confirmed work is not expired mid-task. Retain task outcomes and completed-import receipts after the bytes expire. Cleanup of temporary data never deletes records or originals from a successful import.

## Acceptance scenarios

### A1 — Portable graph

Export a fixture with an empty collection, two collections sharing one asset, an uncollected asset, a model with a sidecar, a project relationship, tag aliases, custom annotations, ordered covers, and a license inherited from a trashed collection. Include a trashed asset and a trashed membership. Import on a separate data directory without the sender's originals. Verify the copied graph, same original bytes and cover order, license text without the purchase grant, working original URLs and local previews, and no trashed references or machine settings.

### A2 — Conflicts and package identity

Import into a receiver with a same-name collection (also test a name reserved in Trash), an identical tag, a conflicting tag branch, a conflicting alias, and existing assets with the same names or bytes. The preview predicts the local copies and reuse. Modify a conflicting name before apply and verify a changed preview must be confirmed again. Upload the same ZIP through the other interface after success and get `already_imported`; export a new ZIP and verify that it creates another copy. Existing assets and definitions are unchanged.

### A3 — Transfer and restart

Interrupt an upload, restart the service, and resume the same ID from the saved offset. Complete the upload and disconnect. Restart during validation, while waiting for confirmation, during confirmed import before commit, and after commit; the same task progresses, waits or remains successful as appropriate. Restart an interrupted export and download a completed ZIP using byte requests that reconstruct the full file. Expire an export and an unconfirmed upload with a controlled clock and verify cleanup, persistent results and untouched imported originals.

### A4 — Failures and permissions

Test malformed ZIPs, unsupported versions, missing originals or cover entries, and dangling references. Force a write failure after file staging or publication but before SQL commit; assert no catalog change or leftover published files. Default read-only MCP cannot discover or call share import tools; write-enabled MCP uses the normal HTTP upload and receives the same preview and result as Web. Existing collection-package workflows and legacy database restores still work.

## Current-document impact

After delivery, publish the supported sharing workflow as a current spec, link it from the architecture and document the new opt-in MCP tools and `serve` requirement in the MCP spec. Keep the existing collection-package format separate.
