# Launch-RealCdda.ps1 -- build (if asked) and launch REAL CDDA with
# the voxel frontend, plus the renderer, in a window. The real-game
# twin of Launch-Sim.ps1: same socket-path contract, but the server
# is cataclysm.exe --frontend=ipc (Winsock AF_UNIX in
# fork/src/voxel_ipc/voxel_server.cpp) instead of sim-server. The
# engine connects to the identical filesystem path either way.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File tools\pc-build\Launch-RealCdda.ps1
#       [-Renderer rt|raster] [-SocketPath path] [-WorkDir path]
#       [-SkipForkBuild] [-SkipEngineBuild] [-DebugBuild]
#       [-StopGameOnExit] [-SocketWaitSeconds 180]
#
# What it does, in order:
#   1. Builds the applied fork: Build-CddaVoxel.ps1 -Stage Real
#      (stages voxel_ipc, applies hooks H1-H8 + backports via
#      tools\fork-apply\apply_fork.py, builds cataclysm.exe in
#      <WorkDir>\build-real). -SkipForkBuild reuses the last build.
#      If apply_fork.py is absent this fails loudly BEFORE building
#      anything: a hookless binary cannot serve --frontend=ipc.
#   2. Builds voxel-engine (release; -DebugBuild for debug,
#      -SkipEngineBuild to reuse).
#   3. Starts cataclysm.exe --frontend=ipc --ipc-path=<socket> from
#      the CDDA checkout dir (so data/ resolves), in its own console
#      window. Default socket: %TEMP%\cdda-voxel.sock -- keep it
#      short: AF_UNIX sun_path holds at most 107 chars and the game
#      refuses (loudly) to truncate a longer path.
#   4. Waits for the socket file to appear. The game only listens at
#      its first send boundary (main-menu draw / first turn), so
#      this wait is also "navigate the menus" time; the engine is
#      NOT started until the socket exists, because its connect
#      retry window is only ~15 s.
#   5. Runs voxel-engine --connect-window <socket> in the
#      foreground. Close the engine window to end the session.
#   6. On engine exit the game is left RUNNING in its console by
#      default (save/quit there -- it is your real game, not a fake
#      server to kill). Pass -StopGameOnExit to stop it instead.
#
# Note: the real fork publishes no <socket>.ui-shm store (that is
# sim-server's UI channel); the engine prints "ui shm open failed"
# and carries on without it. A stale .ui-shm from a sim session is
# removed first so the engine never reads sim UI by mistake.
[CmdletBinding()]
param(
    [string]$SocketPath = "",
    [string]$WorkDir = "",
    [string]$Msys2Root = "",
    [int]$Jobs = 0,
    [int]$SocketWaitSeconds = 180,
    [ValidateSet("rt", "raster")]
    [string]$Renderer = "rt",
    [switch]$SkipForkBuild,
    [switch]$SkipEngineBuild,
    [switch]$SkipDeps,
    [switch]$DebugBuild,
    [switch]$StopGameOnExit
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
Set-Location $repoRoot

# Asset pack: the generated UltiCa pack is gitignored and published
# as a pinned GitHub Release asset (asset-pack.json). Fetch it when
# missing; failure (offline, release not published yet) only means
# the coarse-colour fallback, never a blocked launch.
if ([string]::IsNullOrEmpty($env:CDDA_VOXEL_NO_ASSET_PACK)) {
    try {
        & (Join-Path $scriptDir "Get-AssetPack.ps1")
    } catch {
        Write-Host "   asset pack unavailable: $($_.Exception.Message)"
        Write-Host "   continuing with the coarse-colour fallback world"
    }
}

# Fresh shells can carry a stale PATH (e.g. cargo installed after the
# shell opened): rebuild it from the registry, plus the cargo bin.
$machinePath = [Environment]::GetEnvironmentVariable("Path", "Machine")
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$env:Path = "$machinePath;$userPath;$HOME\.cargo\bin"

if ([string]::IsNullOrEmpty($WorkDir)) {
    $WorkDir = Join-Path ([Environment]::GetFolderPath("MyDocuments")) "cdda-voxel-build"
}
if ([string]::IsNullOrEmpty($SocketPath)) {
    $SocketPath = Join-Path $env:TEMP "cdda-voxel.sock"
}
if ($SocketPath.Length -ge 108) {
    throw "SocketPath is $($SocketPath.Length) chars; AF_UNIX sun_path holds at most 107. Pass a shorter -SocketPath (e.g. C:\Temp\cdda-voxel.sock)."
}

# --- 1. applied fork build -------------------------------------------------
$applyFork = Join-Path $repoRoot "tools\fork-apply\apply_fork.py"
if (-not $SkipForkBuild) {
    if (-not (Test-Path $applyFork)) {
        throw "Hook applier not found: $applyFork -- hooks H1-H8 are applied by tools\fork-apply\apply_fork.py (separate slice, not in this checkout yet). Without it cataclysm.exe has no --frontend=ipc. Merge that slice, or pass -SkipForkBuild if a previous -Stage Real build already exists."
    }
    $buildPs1 = Join-Path $scriptDir "Build-CddaVoxel.ps1"
    $buildParams = @{
        Stage = "Real"
        SkipFullSuite = $true
        WorkDir = $WorkDir
        NoExit = $true
    }
    if ($Jobs -gt 0) { $buildParams["Jobs"] = $Jobs }
    if (-not [string]::IsNullOrEmpty($Msys2Root)) { $buildParams["Msys2Root"] = $Msys2Root }
    if ($SkipDeps) { $buildParams["SkipDeps"] = $true }
    Write-Host "== building applied fork (Build-CddaVoxel.ps1 -Stage Real) =="
    # In-process call: this script already runs under whatever execution
    # policy the user launched it with, so no child PowerShell (and no
    # nested policy bypass) is needed. -NoExit makes the build script
    # return its result in $LASTEXITCODE instead of exiting this host.
    & $buildPs1 @buildParams
    if ($LASTEXITCODE -ne 0) { throw "applied-fork build failed (exit $LASTEXITCODE); see output above and $WorkDir\logs" }
}

$checkoutDir = Join-Path $WorkDir "Cataclysm-DDA"
$gameExe = $null
$recorded = Join-Path $WorkDir "results\real-binary.txt"
if (Test-Path $recorded) {
    $candidate = (Get-Content $recorded -TotalCount 1).Trim()
    if (Test-Path $candidate) { $gameExe = $candidate }
}
if ($null -eq $gameExe) {
    $found = Get-ChildItem -Path (Join-Path $WorkDir "build-real") -Filter "cataclysm.exe" -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found) { $gameExe = $found.FullName }
}
if ($null -eq $gameExe) {
    throw "cataclysm.exe not found under $WorkDir\build-real (recorded path: $recorded). Run without -SkipForkBuild first."
}
if (-not (Test-Path $checkoutDir)) {
    throw "CDDA checkout not found: $checkoutDir (the game runs from there so data\ resolves)"
}

# Preflight the exe format before building/launching anything: a
# truncated link output or an AV-quarantined/replaced file otherwise
# surfaces as a raw Start-Process "not a valid application for this
# OS platform" (2026-12-29). A real cataclysm.exe is tens of MB and
# starts with the MZ header.
$gameExeInfo = Get-Item $gameExe
$headerText = ""
$exeStream = [System.IO.File]::OpenRead($gameExe)
try {
    $headerBytes = New-Object byte[] 2
    if ($exeStream.Read($headerBytes, 0, 2) -eq 2) {
        $headerText = [System.Text.Encoding]::ASCII.GetString($headerBytes)
    }
} finally {
    $exeStream.Dispose()
}
if ($gameExeInfo.Length -gt 2147483647) {
    throw "cataclysm.exe is $($gameExeInfo.Length) bytes -- over the 2GB Windows loader limit, which Windows reports as 'not a valid application for this OS platform'. This is unstripped RelWithDebInfo debug info, not corruption. Rerun without -SkipForkBuild: the build now strips debug info post-link and relinks automatically."
}
if ($gameExeInfo.Length -lt 1048576 -or $headerText -ne "MZ") {
    throw "cataclysm.exe is not a valid Windows executable: $gameExe is $($gameExeInfo.Length) bytes with header '$headerText' (expected MZ, tens of MB). Likely a truncated link or an antivirus-quarantined/replaced file. Delete the exe (or $WorkDir\build-real) and rerun without -SkipForkBuild; check the Bitdefender quarantine for cataclysm.exe."
}
Write-Host "   cataclysm.exe: $($gameExeInfo.Length) bytes, MZ header OK"

# --- 2. engine build -------------------------------------------------------
# The proto crate's build.rs needs flatc exactly 24.3.25 (located via
# $FLATC first, then PATH); provision it like Launch-Sim.ps1 does.
$profile = "release"
if ($DebugBuild) { $profile = "debug" }
$engineExe = Join-Path $repoRoot "target\$profile\voxel-engine.exe"
if (-not $SkipEngineBuild) {
    $flatcOk = $false
    if (-not [string]::IsNullOrEmpty($env:FLATC)) {
        if (Test-Path $env:FLATC) { $flatcOk = $true }
    }
    if (-not $flatcOk) {
        $onPath = Get-Command flatc -ErrorAction SilentlyContinue
        if ($onPath) { $flatcOk = $true }
    }
    if (-not $flatcOk) {
        $flatcDir = Join-Path $repoRoot "target\tools\flatbuffers-24.3.25"
        $flatcExe = Join-Path $flatcDir "flatc.exe"
        if (-not (Test-Path $flatcExe)) {
            Write-Host "== flatc not found; downloading flatbuffers 24.3.25 =="
            New-Item -ItemType Directory -Force $flatcDir | Out-Null
            $zip = Join-Path $flatcDir "Windows.flatc.binary.zip"
            Invoke-WebRequest "https://github.com/google/flatbuffers/releases/download/v24.3.25/Windows.flatc.binary.zip" -OutFile $zip
            # Pinned SHA-256 of the official v24.3.25 Windows.flatc.binary.zip
            # (verified 2026-12-29 against two downloads). Never extract or run
            # a flatc that does not match it.
            $flatcSha256 = "6455f5b6272b908dad073721e21b11720a9fddbae06e28b5c75f8ec458e7fe30"
            $actualSha256 = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($actualSha256 -ne $flatcSha256) {
                Remove-Item $zip -Force -ErrorAction SilentlyContinue
                throw "flatc zip SHA-256 mismatch: got $actualSha256, expected $flatcSha256. Refusing to extract it; download flatbuffers 24.3.25 by hand and set FLATC instead."
            }
            Expand-Archive $zip -DestinationPath $flatcDir -Force
            Remove-Item $zip -Force
        }
        if (-not (Test-Path $flatcExe)) { throw "flatc provisioning failed: $flatcExe missing" }
        $env:FLATC = $flatcExe
        Write-Host "   FLATC=$env:FLATC"
    }
    Write-Host "== building voxel-engine ($profile) =="
    if ($profile -eq "release") {
        cargo build --release -p engine
    } else {
        cargo build -p engine
    }
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
}
if (-not (Test-Path $engineExe)) { throw "missing $engineExe (build first)" }

# --- 3-5. launch game, wait for socket, launch engine ----------------------
# cataclysm.exe links MSYS2 UCRT64 runtime DLLs (libintl, libiconv,
# zlib, winpthread, ...). It runs from the checkout dir, so without
# ucrt64\bin on PATH the loader kills it instantly with
# 0xC0000135 STATUS_DLL_NOT_FOUND (Joey PC run 2026-12-29).
# Resolve MSYS2 the same way Build-CddaVoxel.ps1 does and prepend.
$msysCandidates = @()
if (-not [string]::IsNullOrEmpty($Msys2Root)) { $msysCandidates += $Msys2Root }
if (-not [string]::IsNullOrEmpty($env:MSYS2_ROOT)) { $msysCandidates += $env:MSYS2_ROOT }
$msysCandidates += "C:\msys64"
$msysCandidates += "D:\msys64"
foreach ($cand in $msysCandidates) {
    $ucrtBin = Join-Path $cand "ucrt64\bin"
    if (Test-Path $ucrtBin) {
        $env:Path = "$ucrtBin;$env:Path"
        Write-Host "   PATH: prepended $ucrtBin (game runtime DLLs)"
        break
    }
}

Remove-Item $SocketPath -Force -ErrorAction SilentlyContinue
Remove-Item "$SocketPath.ui-shm" -Force -ErrorAction SilentlyContinue

# The curses build wants a UTF-8 locale; without one it prints a
# "no valid Unicode locale" warning and waits invisibly (Joey PC
# 2026-12-29). Set it in THIS process environment: the game is
# started via ShellExecute below, which inherits it (environment
# variables cannot be set on a UseShellExecute ProcessStartInfo).
if ([string]::IsNullOrEmpty($env:LANG)) { $env:LANG = "en_US.UTF-8" }
if ([string]::IsNullOrEmpty($env:LC_ALL)) { $env:LC_ALL = "en_US.UTF-8" }
Write-Host "   locale: LANG=$env:LANG LC_ALL=$env:LC_ALL"

$staleGame = Get-Process -Name "cataclysm" -ErrorAction SilentlyContinue
if ($staleGame) {
    foreach ($stale in $staleGame) {
        Write-Host "   WARNING: cataclysm.exe already running (pid $($stale.Id)); if it is a leftover invisible instance, kill it first: taskkill /IM cataclysm.exe /F"
    }
}

Write-Host "== starting real CDDA: $gameExe --frontend=ipc --ipc-path=$SocketPath =="
Write-Host "   (its own console window; navigate to a game -- the socket appears at the first send boundary)"
# Both spellings, deliberately: CDDA's process_args matches handler
# flags EXACTLY (main.cpp), so H1 as written in hook_patches.md
# ("--frontend" + 1 arg) only fires for the two-token form, while the
# documented user-facing form is --frontend=ipc. Unhandled tokens are
# skipped by the parser, so passing both works whichever form the
# applied hooks register; the path is identical either way.
#
# Start via ShellExecute, NOT Start-Process: Start-Process inherits
# this console, so the curses game ran with MainWindowHandle=0, no
# visible window, blocked on input nobody could give it (Joey PC
# 2026-12-29, PowerShell launched from cmd). UseShellExecute=$true
# makes Windows create a real new console window for the game; the
# returned Process still carries Id/HasExited/ExitCode for the
# socket-wait loop below.
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $gameExe
$psi.Arguments = "--frontend=ipc --frontend ipc --ipc-path=`"$SocketPath`" --ipc-path `"$SocketPath`""
$psi.WorkingDirectory = $checkoutDir
$psi.UseShellExecute = $true
$psi.CreateNoWindow = $false
$psi.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Normal
$game = [System.Diagnostics.Process]::Start($psi)
Write-Host "   game pid $($game.Id); waiting for its console window..."
$windowDeadline = (Get-Date).AddSeconds(10)
while ((Get-Date) -lt $windowDeadline) {
    if ($game.HasExited) { break }
    $game.Refresh()
    if ($game.MainWindowHandle -ne 0) { break }
    Start-Sleep -Milliseconds 250
}
$game.Refresh()
if (-not $game.HasExited -and $game.MainWindowHandle -eq 0) {
    Write-Host "   WARNING: game is running (pid $($game.Id)) but has no visible window after 10 s. Check Alt+Tab / taskbar; if truly invisible, kill it (taskkill /IM cataclysm.exe /F) and report the launcher output."
}
try {
    $ready = $false
    $deadline = (Get-Date).AddSeconds($SocketWaitSeconds)
    while ((Get-Date) -lt $deadline) {
        if (Test-Path $SocketPath) { $ready = $true; break }
        if ($game.HasExited) {
            if ($game.ExitCode -eq -1073741515) {
                throw "cataclysm.exe exited early with 0xC0000135 STATUS_DLL_NOT_FOUND before creating $SocketPath -- a runtime DLL was not found. The launcher prepends MSYS2 ucrt64\bin to PATH; check that MSYS2 is installed (default C:\msys64, or pass -Msys2Root) and that its ucrt64\bin holds the UCRT64 runtime DLLs."
            }
            throw "cataclysm.exe exited early (code $($game.ExitCode)) before creating $SocketPath -- check its console output; a bad --ipc-path or unapplied hooks are the first suspects"
        }
        Start-Sleep -Milliseconds 250
    }
    if (-not $ready) {
        throw "socket $SocketPath never appeared within $SocketWaitSeconds s. The game listens at its first send boundary (menu draw / first turn); if it is still in character creation, raise -SocketWaitSeconds. The game is left running."
    }
    Write-Host "== socket up; launching renderer: voxel-engine --connect-window (renderer: $Renderer; close the window to end) =="
    $engineArgs = @("--connect-window", $SocketPath, "--renderer", $Renderer)
    if (Test-Path "assets\ultica_run1\materials.json") {
        $engineArgs += @("--textures", "assets\ultica_run1")
        Write-Host "   live props + trees + billboards + menus: ON (model table found in assets\ultica_run1)"
    } else {
        Write-Host "   live furniture props: OFF (no assets\ultica_run1\materials.json)"
    }
    & $engineExe @engineArgs
    $engineExit = $LASTEXITCODE
    Write-Host "== session ended (engine exit $engineExit) =="
} finally {
    if (-not $game.HasExited) {
        if ($StopGameOnExit) {
            Stop-Process -Id $game.Id -Force -ErrorAction SilentlyContinue
            Write-Host "== game stopped (-StopGameOnExit) =="
        } else {
            Write-Host "== game still running in its console (pid $($game.Id)); save/quit there, or pass -StopGameOnExit next time =="
        }
    }
    Remove-Item "$SocketPath.ui-shm" -Force -ErrorAction SilentlyContinue
}
