# Windows Setup and Operation

Run the commands from the repository root in PowerShell. Start with the [build prerequisites and commands](../../README.md#build-from-source).

## Upgrade an Existing Catalog

Back up the catalog and keep copies of any original assets and uploads you need. Stop older web and MCP processes that use this data directory, then rebuild and start the new version. See [collection migration and backup compatibility](../specs/asset-collections.md#legacy-catalogs-and-backups).

## Start and Check the Server

[Start-AssetAtlas.ps1](../../Start-AssetAtlas.ps1) reuses a service if its health endpoint already returns `ok`. Otherwise, it uses the first executable found in `.local/bin/`, `target/release/`, or `target/debug/`. The default address is `http://127.0.0.1:4317/`; use `.\Start-AssetAtlas.ps1 -Port 4318` for another port. Logs are under `logs/` in the data directory (`data/logs/` by default).

If the page does not open, check the health endpoint from the same machine, substituting the port you selected:

```powershell
(Invoke-RestMethod 'http://127.0.0.1:4317/api/health').status
```

If the health check returns `ok` but the browser still times out, check its proxy settings.

To verify a particular build, launch that binary directly on a free port instead of using the script. For example, to check the release build:

```powershell
$env:GAME_DATABASE_ADDR = '127.0.0.1:4318'
.\target\release\game-database.exe serve
```

Confirm the process is listening on the chosen port, check `/api/health` on that port, then open the home page in the browser. Stop the foreground process with `Ctrl+C`.

See [deployment and data boundaries](../architecture.md#deployment-and-data-boundaries) for runtime settings.

## Model GLB Conversion

The GLB worker is part of `serve`. Install Blender 5.x. It checks `GAME_DATABASE_BLENDER`, then the standard `C:\Program Files\Blender Foundation\Blender 5.0\blender.exe` installation, then `blender` on PATH. If preflight fails, fix the configuration and restart the worker; pending work remains pending or is recovered from `running`. Individual failed conversions require the retry button in the model inspector. Run the service under a restricted local account; format validation and staged imports are not a general Blender sandbox.

For an intentional history operation, first take an online SQLite backup and verify disk space and file inventory. For example, from the repository root with a built executable:

```powershell
$catalog = 'D:\Database\game'
$progress = Join-Path $PWD.Path '.local\model-glb\history'
python scripts/model_glb_inventory.py before $catalog $progress
.\target\release\game-database.exe model-glb-backfill $catalog $progress --pilot
python scripts/model_glb_inventory.py pilot $catalog $progress
.\target\release\game-database.exe model-glb-backfill $catalog $progress
.\target\release\game-database.exe model-glb-backfill $catalog $progress --report
python scripts/model_glb_inventory.py after $catalog $progress
```

Inspect pilot results before starting the batch. A format without a successful pilot is left out of the batch; inspect its failures separately. The history command holds a per-catalog worker lock and uses warm Blender processes with periodic recycling. Avoid competing with a new server's GLB worker. Rerun with the same data and progress directories to resume; completed and failed records are not retried. `plan.json`, `events.jsonl` and `progress.json` describe the run; `--report` reconciles current states from SQLite without opening a worker. If the run pauses after a launch, timeout or repeated conversion error, inspect the logs before resuming. `model-glb/` is managed data, not a scan source. Back up that directory along with the SQLite backup when retaining generated GLBs; the database alone holds only their references and state. Continue to back up `uploads/` and indexed originals separately.

## Try the Harbor Sample

Import a local directory from the catalog, or index the bundled [Harbor sample](../../examples/Harbor/) from the command line:

```powershell
.\target\release\game-database.exe index .\examples\Harbor
```

Refresh the catalog and search for `Tidal Caustics`. Open the texture to see the full-size image, its file, and its relationships. Use the collections view to create a collection, add assets, or select a cover. For behavior, see [imports and rescans](../specs/asset-indexing.md), [catalog search](../specs/catalog-search.md), and [collections](../specs/asset-collections.md).

## Connect MCP in Codex

Build the release executable first. Give Codex absolute paths so the working directory does not change which catalog it opens. If the web server uses a custom data directory, replace `$dbDir` with that directory's absolute path.

```powershell
$dbExe = (Resolve-Path '.\target\release\game-database.exe').Path
$dbDir = Join-Path $PWD.Path 'data'
codex mcp add asset-atlas --env "GAME_DATABASE_DATA_DIR=$dbDir" -- $dbExe mcp
```

The registration above is read-only. To grant import access, register with an additional environment variable pointing only to trusted asset folders. For example, to allow the bundled samples:

```powershell
$assets = (Resolve-Path '.\examples').Path
codex mcp add asset-atlas --env "GAME_DATABASE_DATA_DIR=$dbDir" --env "GAME_DATABASE_MCP_IMPORT_ROOTS=$assets" -- $dbExe mcp
```

Reload the MCP client configuration. Pass the absolute path of `examples/Harbor-selection` to `import_collection_package`, or use the [raw ZIP upload example](../specs/collection-packages.md#send-a-package) if the source files live on a different machine.

The web server does not have to stay running for catalog queries or stdio imports. See [Asset Query MCP](../specs/asset-query-mcp.md) for tools and examples.

To drive the browser instead, install Google Chrome and run [`Register-PlaywrightMcp.ps1`](../../scripts/Register-PlaywrightMcp.ps1) after installing the frontend dependencies. Start the web server and open a Codex session that has loaded the new MCP configuration. See [browser verification](development.md#browser-verification) for the interaction flow.
