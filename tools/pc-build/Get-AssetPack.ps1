# Get-AssetPack.ps1 -- download the generated UltiCa asset pack
# (assets\ultica_run1) from the pinned GitHub Release asset in
# asset-pack.json, verify its SHA-256, and extract it into assets\.
#
# The pack is gitignored (48k generated files; materials.json alone
# is 239 MB), so it is published as a Release asset instead of
# living in git history. The launchers call this automatically when
# the pack is missing; run it by hand to fetch or refresh the pack:
#
#   powershell -ExecutionPolicy Bypass -File tools\pc-build\Get-AssetPack.ps1 [-Force]
#
# Without -Force it is a no-op when assets\ultica_run1\materials.json
# already exists. Set CDDA_VOXEL_NO_ASSET_PACK=1 to skip the
# automatic download in the launchers (coarse-colour fallback).
[CmdletBinding()]
param(
    [switch]$Force
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
$LASTEXITCODE = 0

# Script-dir resolution: never trust $PSScriptRoot alone (it can be
# empty under -File); fall back to $PSCommandPath, then the CWD.
$scriptDir = $PSScriptRoot
if ([string]::IsNullOrEmpty($scriptDir)) {
    if (-not [string]::IsNullOrEmpty($PSCommandPath)) {
        $scriptDir = Split-Path $PSCommandPath -Parent
    }
}
if ([string]::IsNullOrEmpty($scriptDir)) { $scriptDir = (Get-Location).Path }
$repoRoot = Split-Path (Split-Path $scriptDir -Parent) -Parent

$manifestPath = Join-Path $scriptDir "asset-pack.json"
if (-not (Test-Path $manifestPath)) { throw "asset pack manifest not found: $manifestPath" }
$manifest = Get-Content $manifestPath -Raw | ConvertFrom-Json

$assetsDir = Join-Path $repoRoot "assets"
$packDir = Join-Path $assetsDir "ultica_run1"
$materials = Join-Path $packDir "materials.json"

if ((Test-Path $materials) -and (-not $Force)) {
    Write-Host "   asset pack present: assets\ultica_run1 (pinned release $($manifest.tag); -Force to re-download)"
    return
}

Write-Host "== downloading asset pack $($manifest.asset) ($($manifest.tag)) =="
Write-Host "   $($manifest.url)"
New-Item -ItemType Directory -Force $assetsDir | Out-Null
$zipPath = Join-Path $assetsDir $manifest.asset
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest $manifest.url -OutFile $zipPath
} catch {
    Remove-Item $zipPath -Force -ErrorAction SilentlyContinue
    throw "asset pack download failed: $($_.Exception.Message) -- fetch $($manifest.url) by hand and extract it into assets\ so assets\ultica_run1\materials.json exists"
}

$actual = (Get-FileHash $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $manifest.sha256.ToLowerInvariant()) {
    Remove-Item $zipPath -Force -ErrorAction SilentlyContinue
    throw "asset pack SHA-256 mismatch: got $actual, manifest pins $($manifest.sha256); download discarded"
}
Write-Host "   SHA-256 verified: $actual"

# The archive contains a top-level ultica_run1\ folder.
Expand-Archive $zipPath -DestinationPath $assetsDir -Force
Remove-Item $zipPath -Force
if (-not (Test-Path $materials)) {
    throw "asset pack extraction did not produce $materials"
}
Write-Host "   asset pack installed: assets\ultica_run1 ($($manifest.materials) materials, $($manifest.models) models, $($manifest.tile_sprites) tile sprites)"
