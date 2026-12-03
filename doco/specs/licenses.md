# Licenses and attribution

A license has a `type` (preset identifier or custom name) and `statement` (the attribution to copy, not an automatically generated license text). `GET /api/licenses` and MCP `list_licenses` return the same preset list. A missing license has unknown permissions and no statement. Existing tags and legacy free-text metadata are preserved; neither establishes use rights.

| `permission` filter | Meaning |
| --- | --- |
| `commercial` | Commercial use allowed, subject to the license conditions |
| `personal` | Personal use allowed, commercial use not allowed |
| `none` | Neither personal nor commercial use allowed |
| `unknown` | Insufficient information, including records with no license |

The server derives the category for known licenses. The category is a filter, not the full terms: for example, a CC BY asset still requires attribution. Custom types take an explicit `permission`, defaulting to `unknown`. For `Proprietary`, a locally confirmed `purchased: true` grants commercial use. Without a confirmed purchase, choose `personal`, `none` or `unknown`; absence of a purchase does not establish personal rights.

## One source per asset

An asset inherits from **one** member collection, regardless of the page it was opened from. Importing files into a collection initializes their source if unset. Adding an existing member by ID or adding an organizational collection does not switch it. No known source means unknown rights. Removing the source membership clears the source, not an asset override. Rescans do not change licenses. Package imports fill unassigned licenses rather than overwriting local edits on retry.

- Collection create/update accepts `license`, e.g. `{"type":"CC-BY-4.0","statement":"…"}`. Editing it immediately affects inheriting members. Collection filters apply to the collection's own license, not an aggregate of its members.
- `PATCH /api/assets/{id}` accepts `license` to override, `inherit_license: true` to remove the override, and `license_source` (member collection name, or empty string to clear). Omitted settings stay unchanged. Asset responses return `license` **after** resolution, plus `inherit_license` and `license_source`. MCP local edits use `set_asset_license`/`set_collection_license` on a write-enabled server.
- Pass `permission` to `POST /api/search` or `GET /api/collections`. Saved asset searches preserve it.
- `import_asset_path`, `import_collection`, `POST /api/import/path`, and package manifests accept licenses. In manifests, top-level `license` applies to the collection; `assets[].license` is a member override. Imports never accept a package's purchase status as a local grant. Confirm any purchase separately.

Trashing a source collection hides its name in ordinary browsing but keeps the effective license on surviving assets. Restoring the collection reveals the source again. Purging it preserves each survivor's effective license as an asset override when that survivor previously inherited it.

## Downloads

`GET /api/assets/{id}/download` and `GET /api/collections/{id}/download` return ZIPs. The read-only MCP equivalents are `download_asset` and `download_collection`. A ZIP contains the registered files and UTF-8 `ATTRIBUTIONS.txt`: each block lists the applicable paths followed by the exact stored statement, including its original line breaks. Identical statements are grouped. Missing text is identified separately, not synthesized. The portable manifest retains the collection license and any differing member terms, but does not convey a purchased commercial entitlement. The raw file endpoint remains available when only the original bytes are wanted. If a client explicitly requests the MCP [GLB representation](asset-query-mcp.md#download-a-collection), the stored statement is unchanged and the attribution paths follow the files actually emitted.
