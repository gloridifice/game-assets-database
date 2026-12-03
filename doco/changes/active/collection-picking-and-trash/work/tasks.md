# Execution tasks

- [x] 1.1 Implement persistent trash transitions and restore provenance
  - Design: [implementation](implement.md)
  - Acceptance: Isolated migration and store tests preserve IDs, prior independent trash, shared assets and effective licenses; batch ordering cannot change the result.
- [x] 1.2 Enforce active-only reads and ordinary deletion semantics
  - Dependencies: 1.1
  - Acceptance: Normal HTTP/MCP browsing, counts, direct access, exports and rescans respect trash; ordinary DELETE cannot purge.
- [x] 2.1 Implement safe permanent deletion with a file preview
  - Dependencies: 1.1
  - Acceptance: Isolated file tests demonstrate managed deletion, indexed default retention and opt-in deletion, protected shared files, stale-plan rejection and recoverable failure. Purge never accepts active objects or client-supplied paths.
- [x] 2.2 Build directory picking and remove its license footer
  - Dependencies: 1.2
  - Acceptance: Directory has accessible pick mode, copy/trash/cancel, cross-filter picks, exact clipboard text and no card license footer. Outside pick mode navigation, permission filtering and detail license are unchanged.
- [x] 2.3 Build trash navigation, restore and confirmed purge
  - Dependencies: 1.2, 2.1
  - Acceptance: Only trash offers permanent deletion, with actual paths, shared exclusions and an unchecked choice for indexed originals; restore and error feedback are visible.
- [x] 3.1 Verify delivery and synchronize current contracts
  - Dependencies: 2.2, 2.3
  - Acceptance: Run backend, build and browser verification against disposable data, update only delivered contracts and record limitations. Leave lifecycle active for review.
  - Blocked: none. Rechecked the overlapping active `model-glb-derivatives` change: the final browser run passed the member model-preview regression and both Trash scenarios. Converter/backfill verification belongs to that change and was not run here.

## Verification

- Verification: `cargo test --locked --offline` — 22 passed (17 Rust unit/API, 5 stdio integration). Proved legacy migration and a backup round trip with Trash, exclusive/independent restore, shared memberships including a previously hidden collection, ranked results, active-only HTTP and MCP reads, and invalidating an open MCP download cursor. Verified survivor license retention after collection purge.
- Verification: same Rust run, Windows file fixtures — passed managed upload, thumbnail and registered derivative deletion; retention of an unregistered sibling artifact; external opt-in and default retention; shared file protection including an unpurged trashed consumer; hard links and a disguised SQLite backup protected; stale identities and client paths rejected; partial filesystem failure journaled and retried. A queued rescan uses the watcher scan path and did not rediscover a retained primary; explicit file import produced a new ID.
- Verification: `node .local/trash-implementation/verify-watcher.mjs` — passed against a disposable server: a filesystem change triggered the actual watcher, which indexed a new file without rediscovering the purged retained path. A separate disposable parent-junction fixture remained protected under explicit opt-in.
- Verification: `cargo build --locked --offline --bin game-database` and `npm --prefix frontend run build` — passed. Targeted `rustfmt --check` passed on Trash-owned Rust surfaces; workspace-wide formatting still reported concurrent GLB edits. `git diff --check` was unavailable because this workspace has no Git metadata.
- Verification: from `frontend/`, `npx --offline playwright test --workers=1 --output=../.local/trash-implementation/full-results` — 20 passed, 10 skipped (project-specific cases and the overlapping real Blender converter test). Both new real-backend tests passed: narrow horizontal controls and keyboard order, cross-filter picks and exact clipboard text (Windows clipboard newline normalized), normal card/detail licensing, move and restore, actual purge paths, unchecked originals, stale-preview error and retry.
- Current contracts synchronized in `doco/architecture.md` and the Trash, collections, packages, catalog search, asset indexing, licensing, and MCP specs. Local Windows volume unlink was tested; other hosts preserve physical files rather than attempting an unverified unlink. Logs/trace: `.local/trash-implementation/`.
- Read the active change and current docs directly because `doco context` refuses the existing `data` junction. All database, file, and browser checks used disposable fixtures. No live catalog startup, migration, file operation, deploy, completion, or archive.
