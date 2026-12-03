# Execution tasks

- [x] 1.1 Implement persistent derivative processing and explicit history backfill
  - Design: [implementation](implement.md)
  - Acceptance: Test FBX, OBJ, Blend, glTF and native GLB handling. Outputs are self-contained; failed states survive restarts, changed sources and rerunning backfill; only explicit retry requeues failures. Originals and asset IDs are preserved.
- [x] 1.2 Connect source imports, model previews, retry and lifecycle
  - Dependencies: 1.1
  - Acceptance: New models from every shared import path are queued without backfilling history. Preview uses GLB, visibly distinguishes failure with reason and offers manual retry. Trash and purge respect managed derivatives.
- [x] 2.1 Support the MCP GLB download variant
  - Dependencies: 1.1
  - Acceptance: Test both ZIP tools, default original bytes, explicit path substitution, manifest/attribution, nonmodels/shared files, cursor consistency, unavailable models and name collisions.
- [x] 3.1 Run isolated verification and document delivered contracts
  - Dependencies: 1.2, 2.1
  - Acceptance: Backend and frontend verification, representative real-converter fixtures and disposable catalog end-to-end pass; docs describe only shipped functionality. Record commands and any limitations.
- [x] 4.1 Back up and run the verified converter on the existing catalog
  - Dependencies: 3.1
  - Acceptance: Verified backup, preflight, pilot then resumable batch; record actual terminal counts by format, errors, inventory checks, and sampled real GLB validation. Do not call queued/running work converted. No loss of originals or unrelated live migrations.

## Verification
- **1.1, 1.2, 2.1:** `cargo test --locked --offline -j 3` passed 17 Rust unit/API tests and 5 stdio integration tests, with build artifacts under `.local/model-glb/verified-target`. `scripts/model_glb_verify.py` passed against a disposable SQLite catalog, transient sources and Blender 5.0.1. It exercised Blender/FBX animation and textures, OBJ, glTF packing, byte-identical native GLB, unsafe and missing inputs, dependency refresh including a single-file root, stable failures across scans/restart/history, manual retry, all shared import paths, MCP ZIP substitution and cursors, and Trash/restore/purge.
- **3.1:** Direct TypeScript, Vite and esbuild commands built `.local/model-glb/web`. Both focused Playwright integration tests passed against an isolated server: visible failure/retry followed by decoded GLB geometry, and inline collection GLB preview. `cargo clippy --locked --offline --all-targets` finished with existing lint warnings. Updated the [GLB contract](../../../../specs/model-glb.md), MCP/package attribution notes and Windows/development guides. The first attempted npm build briefly overwrote `frontend/dist` before rejecting its trailing flag; the four content-hashed pre-build bundles and entry point were reconstructed and restored. A later dist build logged by the concurrent change was left untouched. No new backend was deployed.
- **4.1 (finished):** The additive command opened `D:\Database\game\catalog.sqlite3` directly, never via `serve` or `Store::open`. The online backup `.local/model-glb/history/catalog-before.sqlite3` (227,995,648 bytes, SHA-256 `cc63094f7428f61092ecd451636ac831660a5903ad498081b86d55094a8bbc6c`) passed integrity and foreign-key checks. Baseline: 4,552 FBX, 2,341 OBJ, 2,276 glTF, 1 Blend, and 4,085 native GLB. The native GLBs are excluded.
- **Live pilot:** 7 converted and independently decoded (3 OBJ, 3 glTF, 1 FBX); 3 failed (2 FBX publisher-absolute texture references, 1 Blend). The Blend's original terminal error was a texture load; read-only inspection of a copied source also found unsupported geometry-node modifiers. No terminal pilot record was reset. Batch processing continued for the three independently verified formats only.
- **Terminal counts** (`model-glb-backfill ... --report`):

  | Format | Converted | Failed | Skipped |
  | --- | ---: | ---: | ---: |
  | FBX | 10 | 4,542 | 0 |
  | OBJ | 2,341 | 0 | 0 |
  | glTF | 2,276 | 0 | 0 |
  | Blend | 0 | 1 | 0 |
  | **Total eligible** | **4,627** | **4,543** | **0** |

  No pending, running, or unprocessed eligible records. Every FBX failure reported an absolute or invalid input reference; the inspected examples point to the publisher's workstation. These paths were not followed or matched heuristically. The Blend error remains terminal. No failed record was retried.
- **Post-run independent verification:** `python scripts/model_glb_inventory.py after D:/Database/game .local/model-glb/history` passed. SQLite integrity and foreign-key checks passed; schema (excluding the two additive derivative objects), user version 3, model counts, checked source/catalog tables and SHA-256 for all 18,051 model source/support files matched the backup baseline. All 4,627 ready files had matching size and GLB headers (242,724,748 bytes total); 15 representative outputs across FBX/OBJ/glTF passed independent JSON/BIN and embedded-image checks and Blender reimport with visible geometry. The original process continued serving its health endpoint.
- **Live evidence:** `.local/model-glb/history/{plan.json,events.jsonl,progress.json,terminal-counts.json,pilot-validation.json,inventory-before.json,validation.json}` and `.local/model-glb/reimport-samples.log`. Blocked: none for execution; source-level failures remain recorded. The doco change remains active.
