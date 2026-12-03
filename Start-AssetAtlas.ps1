param([int]$Port = 4317)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$address = "http://127.0.0.1:$Port"
try {
    $health = Invoke-RestMethod -Uri "$address/api/health" -TimeoutSec 2
    if ($health.status -eq 'ok') {
        Write-Output "Asset Atlas is running at $address"
        return
    }
} catch { }
$binary = @('.local/bin/game-database.exe', 'target/release/game-database.exe', 'target/debug/game-database.exe') |
    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (-not $binary) { throw 'Build the backend with cargo build --release first.' }
if (-not (Test-Path -LiteralPath 'frontend/dist/index.html')) { throw 'Build the UI with npm ci and npm run build in frontend first.' }
if (-not $env:GAME_DATABASE_DATA_DIR) { $env:GAME_DATABASE_DATA_DIR = Join-Path $PSScriptRoot 'data' }
$env:GAME_DATABASE_WEB_DIR = Join-Path $PSScriptRoot 'frontend/dist'
$env:GAME_DATABASE_ADDR = "127.0.0.1:$Port"
$logDir = Join-Path $env:GAME_DATABASE_DATA_DIR 'logs'
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$process = Start-Process -FilePath (Resolve-Path -LiteralPath $binary).Path -ArgumentList 'serve' -WorkingDirectory $PSScriptRoot -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $logDir 'server.stdout.log') -RedirectStandardError (Join-Path $logDir 'server.stderr.log')
for ($attempt = 0; $attempt -lt 30; $attempt++) {
    if ($process.HasExited) { throw (Get-Content -LiteralPath (Join-Path $logDir 'server.stderr.log') -Raw) }
    try {
        $health = Invoke-RestMethod -Uri "$address/api/health" -TimeoutSec 1
        if ($health.status -eq 'ok') {
            Write-Output "Asset Atlas is running at $address (PID $($process.Id))"
            return
        }
    } catch { }
    Start-Sleep -Milliseconds 200
}
throw "The service has started, but the health check for $address did not complete. See $logDir."

