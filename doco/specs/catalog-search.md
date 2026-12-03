# Catalog Search and Browsing

## Query Conditions

`POST /api/search` (also available as `POST /api/assets/search`) accepts a query object and returns `items`, `total`, `page`, and `page_size`. Pages start at 1. The default page size is 48, and the maximum is 200. The [MCP interface](asset-query-mcp.md) takes different parameters and uses a cursor, but the same expression and shared filters match the same assets in the same catalog.

- `q` accepts keywords and field expressions. Adjacent conditions imply `AND`. `NOT` takes precedence over `AND`, which takes precedence over `OR`. Use parentheses for grouping and double quotes around values containing spaces. For example, `type:texture AND rating:4..5` matches textures rated four or five stars. Invalid expressions, such as unknown fields or unclosed quotes, return a query error.
- Structured filters narrow the results of `q`. Use `kinds` to restrict asset types, `min_rating` for an inclusive lower bound, and `favorite: true` to return only favorites. Ratings run from one to five stars; unrated assets have a JSON `rating` of `null`.
- Every tag in `tags_all` must match; at least one tag in `tags_any` must match; any match in `tags_not` excludes the asset. Tags can have namespaces and hierarchies. For example, `tags_all: ["environment:coast"]` matches an asset tagged `environment:coast/harbor` with the default `include_descendants: true`. When set to `false`, the parent path does not match an asset with only the child tag.
- A saved query stores its name and conditions, not its results. Opening it runs those conditions against the current catalog.
- Assets in [Trash](catalog-trash.md) do not participate in ranking, pagination, counts, favorites, or relation/project results. Collections in Trash cannot be used to browse members.

## Browser Behavior

The catalog offers grid and list views. `Ctrl+K` or `Cmd+K` focuses search; `/` does the same outside an input. The asset inspector previews content and shows files and relationships. Clearing filters restores results within the current view: the full catalog, favorites, or the members of the open collection.

In grid view, use the minus and plus buttons beside the result count to resize the cards and thumbnails. The number of columns adapts to the available width, down to a single full-width column at the largest available size. The browser remembers separate sizes for the library and favorites. List view does not show or use the size controls.

On desktop, drag the right edge of the navigation sidebar or focus it and press Left or Right to resize it. The browser remembers the width; narrow screens still use the navigation drawer.

The floating toolbar stays at the right of the library, favorites, collection directory, and collection member lists while scrolling. Its only button returns to the top without changing filters or pages. Asset cards display non-empty descriptions in both grid and list views. Collection directory cards have no description field.

The first visit defaults to dark mode. The browser remembers the choice of light, dark, or system appearance. On a narrow screen, pressing `Esc` while viewing a full-size texture closes the image and returns focus to the control that opened it. Pressing `Esc` again closes the inspector and returns focus to the asset. This also works with reduced motion enabled.

Related tests: [expression parsing](../../backend/src/query.rs), [store queries and saved searches](../../backend/src/store/tests.rs), and [browser behavior](../../frontend/e2e/catalog.spec.ts).
