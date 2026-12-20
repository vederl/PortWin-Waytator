# Build a release waytator.exe and copy it to dist\.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Push-Location $root
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    New-Item -ItemType Directory -Force -Path (Join-Path $root "dist") | Out-Null
    Copy-Item (Join-Path $root "target\release\waytator.exe") (Join-Path $root "dist\waytator.exe") -Force
    Write-Host "Built dist\waytator.exe"
} finally {
    Pop-Location
}
