# Execution tasks

- [x] 1.1 Define the v1 ZIP projection and validator; implement export and stage verified originals.
  - Design: [ZIP v1](implement.md#zip-v1)
  - Acceptance: A fixture exports its active graph and portable originals as in [A1](specs/catalog-sharing.md#a1--portable-graph); malformed or missing entries fail as in [A4](specs/catalog-sharing.md#a4--failures-and-permissions).

- [x] 1.2 Implement durable upload offsets, task state, and the `serve` worker.
  - Design: [Job and transfer contracts](implement.md#job-and-transfer-contracts)
  - Acceptance: Interrupted upload, validation, and export resume under the same ID; retention removes temporary files, and download supports ranges as in [A3](specs/catalog-sharing.md#a3--transfer-and-restart).

- [x] 2.1 Build import previews, conflict planning, and the atomic publication transaction.
  - Dependencies: 1.1, 1.2
  - Acceptance: [A1](specs/catalog-sharing.md#a1--portable-graph) round-trips into an independent catalog. [A2](specs/catalog-sharing.md#a2--conflicts-and-package-identity) proves remapping, re-confirmation and deduplication. Pre-commit failure and restart verify [A3](specs/catalog-sharing.md#a3--transfer-and-restart) and [A4](specs/catalog-sharing.md#a4--failures-and-permissions), including restore compatibility.

- [x] 3.1 Add the Web share section and write-enabled MCP import tools.
  - Dependencies: 2.1
  - Acceptance: Web users can reopen the task list, resume an upload, confirm a preview and download an export. MCP can import the same ZIP over HTTP, confirm it and poll by job ID; read-only MCP cannot start or confirm one. Cover [A2](specs/catalog-sharing.md#a2--conflicts-and-package-identity) through [A4](specs/catalog-sharing.md#a4--failures-and-permissions).

- [x] 4.1 Run end-to-end verification and publish the delivered contracts.
  - Dependencies: 3.1
  - Acceptance: Run Rust and frontend builds/tests and exercise [all acceptance scenarios](specs/catalog-sharing.md#acceptance-scenarios) with isolated data directories, including a real service restart. Confirm existing collection-package import and backup/restore still work. Add the current share spec and update the architecture and MCP spec to match delivery.

## Verification

- Verification: `cargo test --locked`: 24 passed. The sharing tests use independent catalog roots and exercise A1–A4: original/cover bytes, active relationships and attribution, conflict re-preview, cross-transport receipts, byte ranges, restart at saved upload/export/validation/publication checkpoints, persisted expiry, and rollback after file publication. The existing collection ZIP and backup/restore tests still pass.
- Verification: The round-trip fixture also exercises file-parallel ZIP assembly and rejects an export when an original in a separate compression shard is missing. In the local debug build, a synthetic 12-file (144 MiB) export had a median of 6.10 s with parallel compression versus 19.71 s serial (three runs each).
- Verification: `npm --prefix frontend run build`: passed. Playwright `--project=integration --workers=1`: 15 passed, 2 skipped; `--project=ui --workers=1`: 8 passed, 9 skipped. The new browser case uses a dedicated catalog and checks resume after refresh, explicit review and confirm, and the 320 px layout.
- Verification: Inspected the sharing section at desktop width and the preview at 320 px with reduced motion. At 320 px in RTL the page did not overflow and the confirmation button stayed within the viewport. Native browser zoom at 200% and ZIPs larger than 4 GiB were not exercised.
- Verification: `cargo clippy --locked --all-targets` finished with 19 warnings outside the new sharing code. `git diff --check` passed. The current [catalog share spec](../../../../specs/catalog-sharing.md), architecture and MCP guide now describe the implemented contract.
