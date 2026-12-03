# Asset Collections

## Collections, Members, and Tags

A collection has its own ID, name, and tags. An empty collection can be created, found in search, and given a cover. `GET /api/collections` accepts `q` for a name substring and `tag` for a collection tag. Tag aliases work, but the filter does not include descendant tags. The two filters can be combined. The summary reports member count as `count` and cover count as `cover_count`.

Adding the same asset twice does not create a duplicate member. Collections and assets share a tag vocabulary, but tagging a collection does not change its members' tags. Tag statistics report separate `count` and `collection_count` values for assets and collections. In [catalog search](catalog-search.md), `collection_id` restricts results to collection members and can be combined with other filters. Moving a collection to [Trash](catalog-trash.md) also moves its active exclusive members; shared members stay active and files stay in place. Removing the last member does not delete the collection.

## Browsing members

Collection detail includes `member_types`, a map of asset kinds to member counts. The member page searches, sorts and paginates each matching kind separately. Audio assets share the same playback and seek bar in the library, favorites, collections, member picker and details. Starting another track pauses the previous one. Type grouping and in-place GLB/glTF previews remain specific to collection members; neither changes the main library's ordering or the collection directory.

The directory card shows the cover, name, member count, and tags. Licensing stays in the permission filter and the collection detail, not in the card footer.

The bottom-right **多选合集** control enters pick mode. Enter or Space selects a focused card instead of opening it. Selections survive search, tag, and permission changes. **复制** writes one `名称（ID: 42）` line per picked collection, in pick order, with no trailing newline, members, or metadata. Embedded line breaks in names become spaces so each collection stays on one line. Copy leaves picks intact; **取消** or Escape clears them. **回收** confirms one batch move to Trash. Outside pick mode, selecting a card opens it as before.

The collection directory has its own card size controls beside the search field. Collection detail has the same grid controls as the asset library, beside the member result count. The browser remembers one size for the directory and one for the member grid across all collections. Adjusting the member grid leaves the cover gallery and type groups intact.

## Covers

- Upload a cover or select an image from the catalog. Either way, the collection stores an independent copy of the image bytes. Selecting a catalog image does not add that asset as a member.
- Both sources accept only decodable PNG, JPEG, or WebP images up to 8 MiB each. Requests over the byte limit return HTTP 413; unsupported formats return 400.
- `GET /api/collections/{id}` returns `covers` in display order, with `id`, `name`, and `mime_type` for each. The first cover appears on the collection card. `primary_cover_id` is `null` when there are no covers. The cover viewer can move a cover earlier or later in the list, or remove it. A reorder request must list every current cover ID exactly once; otherwise it returns 409 and leaves the order unchanged.
- Reading a cover requires the collection ID and a cover ID belonging to that collection. HTTP returns image bytes; [MCP](asset-query-mcp.md) returns an image content block.

## Batch Imports

Use [collection packages](collection-packages.md) for a folder or ZIP with selected member files, per-asset tags, collection tags, and ordered covers. Alternatively, the opt-in MCP `import_collection` tool accepts members and cover sources inline. These operations append metadata; they never clear existing members or replace the primary cover on a retry.

## Legacy Catalogs and Backups

On first opening a legacy catalog, Asset Atlas automatically migrates name-based collections and their memberships. For example, `Harbor` and `harbor` merge, while member asset IDs, ratings, and favorite status stay the same. Restoring a legacy backup also converts its name-based memberships.

Database backups include collections, memberships, tags, cover order, and image bytes. Restored covers do not need the original image. A database backup does not include the source files referenced by path imports or files in `uploads/`.

Related tests: [legacy catalogs and backups](../../backend/src/store/tests.rs), [tags and cover bytes after restore](../../backend/src/api/tests.rs), and [cover ordering and member search](../../frontend/e2e/catalog.spec.ts).
