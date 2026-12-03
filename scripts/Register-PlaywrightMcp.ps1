$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$cli = Join-Path $project 'frontend/node_modules/playwright-core/cli.js'
if (-not (Test-Path -LiteralPath $cli -PathType Leaf)) {
    throw "Install the project dependencies first: npm --prefix frontend ci"
}

$node = (Get-Command node.exe).Source
codex mcp add playwright -- $node $cli mcp --browser chrome --headless --isolated
exit $LASTEXITCODE
