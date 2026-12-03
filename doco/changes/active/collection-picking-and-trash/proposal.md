<!-- doco:lifecycle v=1 created-at=2026-12-02T15:07:43Z completed-at=- archived-at=- -->
# Collection picking and catalog trash

## Purpose
Let users tell an agent exactly which collections they picked without copying thousands of members. Replace immediate catalog deletion with a recoverable stage and an explicit decision before removing files from disk.

## Scope and acceptance
- In the collection directory only, a bottom-right picker toggles multi-selection. Its horizontal actions copy, trash or cancel. Copy emits one plain-text `名称（ID: 42）` line per collection and nothing else. Keep selections across filters and keep normal card navigation, masonry, zoom and keyboard order. Remove the directory card license footer, not license data, filters or the detail disclosure.
- Trash either assets or collections. Automatically trash active assets referenced by exactly one collection when that collection is trashed. Count memberships before changing the batch: assets belonging to multiple collections stay active even if all those collections were selected. Restore a collection and the assets still in trash because of that collection; leave independently trashed items alone.
- Ordinary UI, queries, counts, downloads and agent browsing exclude trashed records. Trash retains identities, memberships, covers and licenses. No direct permanent deletion of active objects through normal routes. Provide a trash page with restore and confirmed permanent deletion.
- Purging a collection deletes its record and covers, not other unselected records or their files. Purging an asset removes its owned files; indexed originals are retained unless the user explicitly opts in after seeing the affected paths. Protect shared files. Test only with disposable catalogs and files.
- No automatic emptying, directory-tree deletion, new agent write tools, expanded clipboard metadata or changes to member card styling.

## Result
Pending — not completed.
