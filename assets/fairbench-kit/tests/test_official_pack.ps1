<#
.SYNOPSIS
  Gap 4 synthetic harness for the official zip export. No game launches.

  Builds fixture run directories under %TEMP%, packs them with
  scripts\pack_official.ps1 (real scrub via the bundled CLI), extracts the
  official zips and asserts layout, naming, metadata fields, the shrink
  loop bound, PII scrubbing, trio atomicity and probe scoping. Also checks
  the pc-info collector on this machine and that a malformed -RunCode
  throws in both pack_official.ps1 and run_fairbench.ps1 (before any exe
  validation). Exit code 0 only when every assertion passes.
#>
# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param()

$ErrorActionPreference = 'Continue'
try { Import-Module Microsoft.PowerShell.Utility -ErrorAction Stop } catch { }
$Inv = [Globalization.CultureInfo]::InvariantCulture
$KitRoot = Split-Path -Parent $PSScriptRoot
$RunnerPath = Join-Path $KitRoot 'run_fairbench.ps1'
$PackPath = Join-Path $KitRoot 'scripts\pack_official.ps1'
$PcInfoPath = Join-Path $KitRoot 'scripts\pc_info.ps1'
$CliPath = Join-Path $KitRoot 'activity-workbench-cli.exe'

$script:Failures = New-Object System.Collections.Generic.List[string]
$script:Passes = 0
function Assert-True([bool]$Cond, [string]$Msg) {
    if ($Cond) { $script:Passes++; Write-Host "  PASS: $Msg" }
    else { $script:Failures.Add($Msg); Write-Host "  FAIL: $Msg" -ForegroundColor Red }
}
function Assert-Equal($Actual, $Expected, [string]$Msg) {
    Assert-True ($Actual -eq $Expected) "$Msg (expected [$Expected], got [$Actual])"
}
function Write-FixtureJson($Obj, [string]$Path) {
    $parent = Split-Path -Parent $Path
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    ($Obj | ConvertTo-Json -Depth 7) | Set-Content -LiteralPath $Path -Encoding utf8
}
function New-TestPng([string]$Path, [int]$W, [int]$H, [int]$Seed) {
    if (-not ('System.Drawing.Image' -as [type])) { Add-Type -AssemblyName System.Drawing }
    $parent = Split-Path -Parent $Path
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    $bmp = New-Object System.Drawing.Bitmap $W, $H
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $rnd = New-Object System.Random $Seed
    $g.Clear([System.Drawing.Color]::FromArgb(40, 90, 160))
    for ($i = 0; $i -lt 400; $i++) {
        $brush = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb($rnd.Next(256), $rnd.Next(256), $rnd.Next(256)))
        $g.FillRectangle($brush, $rnd.Next($W), $rnd.Next($H), $rnd.Next(120), $rnd.Next(120))
        $brush.Dispose()
    }
    $g.Dispose()
    $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}
function Get-ZipImageWidth([string]$Path) {
    if (-not ('System.Drawing.Image' -as [type])) { Add-Type -AssemblyName System.Drawing }
    $img = [System.Drawing.Image]::FromFile($Path)
    try { return $img.Width } finally { $img.Dispose() }
}
function Invoke-Pack($ArgsHash) {
    $out = @(& $PackPath @ArgsHash)
    $line = @($out | Where-Object { "$_" -match '^\{' }) | Select-Object -Last 1
    if (-not $line) { return $null }
    return ("$line" | ConvertFrom-Json)
}

$root = Join-Path $env:TEMP ("fairbench_gap4_test_" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force -Path $root | Out-Null
Write-Host "Gap 4 synthetic harness root: $root"

try {
    # ---- AST -----------------------------------------------------------------
    Write-Host "`n[AST]"
    foreach ($f in @($RunnerPath, $PackPath, $PcInfoPath)) {
        $tok = $null; $errs = $null
        $null = [System.Management.Automation.Language.Parser]::ParseFile($f, [ref]$tok, [ref]$errs)
        Assert-Equal @($errs).Count 0 "AST 0 errors: $(Split-Path -Leaf $f)"
    }

    # ---- pc-info collector (real machine) -------------------------------------
    Write-Host "`n[pc-info collector]"
    $pcReal = & $PcInfoPath
    $pcKeys = @($pcReal.Keys)
    foreach ($k in @('cpu', 'cores', 'threads', 'gpus', 'nvidiaSmi', 'ramGb', 'ramSpeedMhz', 'windows', 'laptop', 'presentMon', 'kitDate')) {
        Assert-True ($k -in $pcKeys) "pc-info has key $k"
    }
    foreach ($bad in @('username', 'hostname', 'serial', 'ip', 'mac')) {
        Assert-True ($bad -notin $pcKeys) "pc-info has no $bad key"
    }
    Assert-True (-not [string]::IsNullOrWhiteSpace("$($pcReal.cpu)")) 'pc-info cpu non-empty'
    Assert-True ([int]$pcReal.cores -ge 1 -and [int]$pcReal.threads -ge [int]$pcReal.cores) 'pc-info cores/threads sane'
    Assert-True (@($pcReal.gpus).Count -ge 1 -and $pcReal.gpus[0].name -and $null -ne $pcReal.gpus[0].driver) 'pc-info gpus[0] name+driver'
    Assert-True ([double]$pcReal.ramGb -gt 0) 'pc-info ramGb > 0'
    Assert-True ($null -eq $pcReal.ramSpeedMhz -or [int]$pcReal.ramSpeedMhz -gt 0) 'pc-info ramSpeedMhz int-or-null'
    Assert-True (-not [string]::IsNullOrWhiteSpace("$($pcReal.windows)")) 'pc-info windows non-empty'
    Assert-True ($pcReal.laptop -is [bool] -and $pcReal.presentMon -is [bool]) 'pc-info laptop/presentMon bool'
    Assert-Equal "$($pcReal.kitDate)" '2026-12-19' 'pc-info kitDate literal'

    # ---- Fixture run dir --------------------------------------------------------
    Write-Host "`n[fixture]"
    $runDir = Join-Path $root 'run1'
    New-Item -ItemType Directory -Force -Path (Join-Path $runDir 'logs') | Out-Null
    $fakeExeRel = 'C:\Users\FakeUser\builds\vodka-ss-2\vodka.exe'
    Write-FixtureJson ([ordered]@{
        runId = 'fairbench_vodka_abcdef12_series-x_20261219_120000'
        startedUtc = '2026-12-19T12:00:00.0000000Z'
        profile = 'series-x'; buildName = 'vodka-ss-2'; commitId = 'abcdef12'
        family = 'victory'; envPrefix = 'VICTORY'; envPrefixes = @('VICTORY')
        exePath = $fakeExeRel; gameExe = 'C:\Users\FakeUser\game.exe'
        gpuName = 'FakeGPU'; gpuDriver = '1.0'; osBuild = 'Windows build 1'
    }) (Join-Path $runDir 'manifest.json')
    Write-FixtureJson ([ordered]@{
        standard = 'our fair standard'; profile = 'series-x'; consoleValuesHeld = $true
        findings = @()
    }) (Join-Path $runDir 'fair.json')

    function New-Metrics($PassName, $AvgFps, $MedianMs, $P99Ms, $ValidFrames, $PeakVram, $PeakWs) {
        return [ordered]@{
            pass = $PassName; generatedUtc = '2026-12-19T12:05:00Z'
            presentmon = [ordered]@{
                present = $true; totalRows = 12000; validFrames = $ValidFrames
                avgFps = $AvgFps; medianFps = $AvgFps; low1Fps = 50.0
                medianMs = $MedianMs; p90Ms = 18.0; p95Ms = 19.0; p99Ms = $P99Ms; maxMs = 90.0
                stutter = [ordered]@{ gt50msCount = 3; gt100msCount = 1 }
            }
            hardware = [ordered]@{
                present = $true; samples = 300; peakVramMb = $PeakVram; avgVramMb = 8000
                vramBudgetMb = 16384; peakWorkingSetMb = $PeakWs; peakPrivateMb = 5500
                peakSystemCommitMb = 20000; minFreeRamMb = 12000; avgGpuLoadPct = 70.0; peakGpuLoadPct = 95.0
            }
        }
    }
    Write-FixtureJson (New-Metrics 'pass0_prologue' 60.1 16.4 20.1 9000 9000 6000) (Join-Path $runDir 'metrics_pass0.json')
    Write-FixtureJson (New-Metrics 'pass3_city' 59.5 16.8 22.0 11000 10000 7000) (Join-Path $runDir 'metrics_pass3.json')
    Write-FixtureJson ([ordered]@{ name = 'pass0_prologue'; status = 'COMPLETED'; exitCode = 0; reachedWorld = $true; elapsedSec = 95.0; reason = ''; started = '2026-12-19T12:01:00' }) (Join-Path $runDir 'pass0_status.json')
    Write-FixtureJson ([ordered]@{ name = 'pass3_city'; status = 'COMPLETED'; exitCode = 0; reachedWorld = $true; elapsedSec = 120.0; reason = ''; started = '2026-12-19T12:05:00' }) (Join-Path $runDir 'pass3_status.json')

    $hwLines = @('timestamp_utc,elapsed_s,pid,dedicated_vram_mb,vram_total_mb,process_ws_mb,process_private_mb,system_commit_mb,free_ram_mb,gpu_load_pct')
    for ($i = 0; $i -lt 300; $i++) {
        $hwLines += ('2026-12-19T12:00:00Z,{0},4242,{1},16384,{2},5000,20000,12000,70' -f $i, (8000 + $i), (5000 + $i))
    }
    ($hwLines -join "`r`n") | Set-Content -LiteralPath (Join-Path $runDir 'hw_telemetry_pass3.csv') -Encoding utf8
    $pmLines = @('TimeInMs,MsBetweenPresents')
    for ($i = 0; $i -lt 200; $i++) {
        $ft = if (($i + 1) % 50 -eq 0) { 100.0 } else { 16.7 }
        $pmLines += ('{0},{1}' -f [math]::Round($i * 16.7, 1), $ft)
    }
    ($pmLines -join "`r`n") | Set-Content -LiteralPath (Join-Path $runDir 'presentmon_pass3.csv') -Encoding utf8
    "runtime log exe=$fakeExeRel username=FakeUser" | Set-Content -LiteralPath (Join-Path $runDir 'logs\runtime_pass3.log') -Encoding utf8
    "full log started" | Set-Content -LiteralPath (Join-Path $runDir 'logs\runtime_full.log') -Encoding utf8
    New-TestPng (Join-Path $runDir 'results_screen.png') 800 450 7
    New-TestPng (Join-Path $runDir 'sheet_prologue.png') 2400 1350 11
    New-TestPng (Join-Path $runDir 'shots_openworld\shot1.png') 1200 675 13

    # Fake sibling build-info (no source -> synthesis must fill from git).
    $siblingDir = Join-Path $root 'builds\vodka-ss-2\build-info'
    New-Item -ItemType Directory -Force -Path $siblingDir | Out-Null
    Write-FixtureJson ([ordered]@{
        name = 'vodka'; display = 'Vodka Display'
        commit = 'abcdef1234567890abcdef1234567890abcdef12'
        family = 'victory'; envPrefix = 'VICTORY'; runExe = 'vodka.exe'
        title_args = @('-skipThing')
    }) (Join-Path $siblingDir 'vodka.json')

    # Fake git repo for source/commit synthesis.
    $repoDir = Join-Path $root 'repo'
    New-Item -ItemType Directory -Force -Path $repoDir | Out-Null
    & git -C $repoDir init -q 2>$null | Out-Null
    & git -C $repoDir config user.email 'test@example.invalid' | Out-Null
    & git -C $repoDir config user.name 'Gap4 Test' | Out-Null
    'x' | Set-Content -LiteralPath (Join-Path $repoDir 'README.txt') -Encoding utf8
    & git -C $repoDir add . 2>$null | Out-Null
    & git -C $repoDir commit -qm init 2>$null | Out-Null
    & git -C $repoDir remote add origin 'https://github.com/example/jaxe.git' 2>$null | Out-Null
    $gitHead = ((& git -C $repoDir rev-parse HEAD 2>$null) -join '').Trim()
    Assert-True ($gitHead -match '^[0-9a-f]{40}$') "fake git repo HEAD resolved ($gitHead)"

    $fakeExePath = Join-Path $root 'builds\vodka-ss-2\vodka.exe'

    # ---- Pack fixture 1 ---------------------------------------------------------
    Write-Host "`n[pack fixture 1]"
    $zipsDir = Join-Path $root 'zips'; $outDir = Join-Path $root 'out'
    $res = Invoke-Pack @{
        RunDir = $runDir; BuildName = 'vodka-ss-2'; Profile = 'series-x'
        RunCode = 'AV-A1B2C3D4E5F60987'; ExePath = $fakeExePath; RepoPath = $repoDir
        OutZipDir = $zipsDir; OutCopyDir = $outDir; ScrubCli = $CliPath
    }
    Assert-True ($null -ne $res) 'pack returned result JSON'
    if ($res) {
        Assert-Equal "$($res.status)" 'ok' 'pack status ok'
        Assert-Equal "$($res.officialZipName)" 'vodka-sx.zip' 'zip name vodka-ss-2 + series-x -> vodka-sx.zip'
        Assert-True ([double]$res.officialSizeBytes -le 20MB) "zip <= 20MB ($($res.officialSizeBytes))"
        Assert-Equal "$($res.officialError)" '' 'officialError empty on success'
        $zipPath = Join-Path $zipsDir 'vodka-sx.zip'
        Assert-True (Test-Path -LiteralPath $zipPath) 'official zip in zips dir'
        Assert-True (Test-Path -LiteralPath (Join-Path $outDir 'vodka-sx.zip')) 'official zip copied to out dir'
        if (Test-Path -LiteralPath $zipPath) {
            Assert-Equal "$($res.officialSha256)" ((Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash) 'sha256 matches delivered zip'
        }
    }

    # ---- Extract + entry/metadata assertions -------------------------------------
    Write-Host "`n[extracted official zip]"
    $extractDir = Join-Path $root 'extract1'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory((Join-Path $zipsDir 'vodka-sx.zip'), $extractDir)
    foreach ($entry in @(
        'build-info.json', 'run-info.json', 'pc-info.json', 'site.json', 'fair.json',
        'prologue.json', 'openworld.json', 'run.json', 'queue-run.log',
        'logs\runtime_pass3.log', 'logs\runtime_full.log',
        'results_screen.jpg', 'sheet_prologue.jpg', 'shots_openworld\shot1.jpg',
        'manifest.json', 'metrics_pass3.json', 'hw_telemetry_pass3.csv', 'pass3_status.json')) {
        Assert-True (Test-Path -LiteralPath (Join-Path $extractDir $entry)) "entry present: $entry"
    }
    $pngLeft = @(Get-ChildItem -LiteralPath $extractDir -Recurse -Filter '*.png')
    Assert-Equal $pngLeft.Count 0 'zero .png entries (all re-encoded to JPEG)'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $extractDir 'presentmon_pass3.csv'))) 'presentmon CSV excluded'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $extractDir 'OUT-OF-MEMORY.json'))) 'no OOM file in non-OOM fixture'

    $bi = Get-Content -LiteralPath (Join-Path $extractDir 'build-info.json') -Raw | ConvertFrom-Json
    Assert-Equal "$($bi.name)" 'vodka' 'build-info name stripped of rerun suffix'
    Assert-Equal "$($bi.display)" 'Vodka Display' 'build-info display preserved from sibling'
    Assert-Equal "$($bi.source)" 'https://github.com/example/jaxe.git' 'build-info source synthesized from git remote'
    Assert-Equal "$($bi.commit)" 'abcdef1234567890abcdef1234567890abcdef12' 'build-info commit preserved from sibling'
    Assert-Equal "$($bi.family)" 'victory' 'build-info family'
    Assert-Equal "$($bi.envPrefix)" 'VICTORY' 'build-info envPrefix'
    Assert-Equal (@($bi.title_args) -join ',') '-skipThing' 'build-info snake_case extra preserved'
    Assert-True ([bool]$bi.ready -eq $true) 'build-info ready true (sibling existed)'

    $ri = Get-Content -LiteralPath (Join-Path $extractDir 'run-info.json') -Raw | ConvertFrom-Json
    Assert-Equal "$($ri.code)" 'AV-A1B2C3D4E5F60987' 'run-info code'
    Assert-Equal "$($ri.kit)" '2026-12-19-fairbench-kit4' 'run-info kit label'
    Assert-Equal "$($ri.standard)" 'fair test: console settings at 60 fps, shortcuts off' 'run-info standard verbatim'
    Assert-True ("$($ri.started)" -match '^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}$') 'run-info started sortable local'
    Assert-True ($null -ne $ri.utcOffsetMin) 'run-info utcOffsetMin present'

    $pci = Get-Content -LiteralPath (Join-Path $extractDir 'pc-info.json') -Raw | ConvertFrom-Json
    Assert-True (-not [string]::IsNullOrWhiteSpace("$($pci.cpu)")) 'zip pc-info cpu non-empty (generated)'
    Assert-True (@($pci.gpus).Count -ge 1 -and $pci.gpus[0].name) 'zip pc-info gpu present'
    Assert-True ([double]$pci.ramGb -gt 0) 'zip pc-info ramGb > 0'
    Assert-True ($null -ne $pci.cores -and $null -ne $pci.threads) 'zip pc-info cores/threads present'

    $site = Get-Content -LiteralPath (Join-Path $extractDir 'site.json') -Raw | ConvertFrom-Json
    Assert-Equal "$($site.consoleProfile)" 'series-x' 'site consoleProfile'
    Assert-Equal "$($site.standard)" 'fair test: console settings at 60 fps, shortcuts off' 'site standard verbatim'
    Assert-Equal "$($site.protocol)" 'fairbench-legacy' 'site protocol legacy (no openworld-named pass)'
    Assert-Equal "$($site.frameTime.totalFrames)" '11000' 'site frameTime.totalFrames from pass3'
    Assert-Equal "$($site.frameTime.medianMs)" '16.8' 'site frameTime.medianMs from pass3'
    Assert-Equal "$($site.frameTime.over50Ms)" '3' 'site frameTime.over50Ms'
    Assert-Equal "$($site.frameTime.over100Ms)" '1' 'site frameTime.over100Ms'
    Assert-Equal "$($site.frameTime.longestMs)" '90' 'site frameTime.longestMs from maxMs'
    Assert-Equal "$($site.memory.peakVramMb)" '10000' 'site memory.peakVramMb from pass3'
    Assert-True ([math]::Abs([double]$site.memory.avgRamMb - 5149.5) -lt 0.01) "site memory.avgRamMb computed from CSV (got $($site.memory.avgRamMb))"
    Assert-Equal "$($site.memoryTimeline.budgetGb)" '16' 'site timeline budgetGb = 16384MB/1024'
    Assert-Equal @($site.memoryTimeline.points).Count 60 'site timeline points downsampled 300 rows -> 60'
    Assert-Equal "$($site.memoryTimeline.points[0].t)" '0:00' 'site timeline first label m:ss'
    Assert-Equal "$($site.memoryTimeline.points[1].t)" '0:05' 'site timeline second label (every 5th row)'
    Assert-True ($null -eq $site.rayTracing.offFps) 'site rayTracing.offFps null in legacy protocol'
    Assert-Equal "$($site.rayTracing.onFps)" '59.5' 'site rayTracing.onFps from pass3'

    $ow = Get-Content -LiteralPath (Join-Path $extractDir 'openworld.json') -Raw | ConvertFrom-Json
    Assert-Equal "$($ow.tag)" 'openworld' 'openworld.json tag'
    Assert-Equal "$($ow.run_code)" 'AV-A1B2C3D4E5F60987' 'openworld run_code'
    Assert-True ([bool]$ow.reached_world -and -not [bool]$ow.crashed) 'openworld reached_world=true crashed=false'
    Assert-Equal "$($ow.avg_fps)" '59.5' 'openworld avg_fps from pass3'
    Assert-Equal "$($ow.started)" '2026-12-19T12:05:00' 'openworld started from pass status'
    Assert-True ([math]::Abs([double]$ow.ram_ws_avg_mb - 5149.5) -lt 0.01) 'openworld ram_ws_avg_mb computed from CSV'
    Assert-Equal "$($ow.drops)" '4' 'openworld drops computed from PresentMon CSV'
    Assert-Equal "$($ow.freezes)" '0' 'openworld freezes computed from PresentMon CSV'
    $pro = Get-Content -LiteralPath (Join-Path $extractDir 'prologue.json') -Raw | ConvertFrom-Json
    Assert-Equal "$($pro.avg_fps)" '60.1' 'prologue.json from pass0'

    $sheetW = Get-ZipImageWidth (Join-Path $extractDir 'sheet_prologue.jpg')
    Assert-True ($sheetW -le 3200) "sheet JPEG width <= 2x step width ($sheetW <= 3200)"
    $screenW = Get-ZipImageWidth (Join-Path $extractDir 'results_screen.jpg')
    Assert-True ($screenW -le 1600) "results JPEG width <= step width ($screenW <= 1600)"

    $needleHits = 0
    foreach ($tf in @(Get-ChildItem -LiteralPath $extractDir -Recurse -File | Where-Object { $_.Extension -in @('.json', '.log', '.csv', '.txt') })) {
        if ((Get-Content -LiteralPath $tf.FullName -Raw) -match 'FakeUser') { $needleHits++ }
    }
    Assert-Equal $needleHits 0 'no FakeUser needle survives scrub in text entries'

    # ---- Naming: profile wins over embedded suffix --------------------------------
    Write-Host "`n[naming]"
    $res2 = Invoke-Pack @{
        RunDir = $runDir; BuildName = 'vodka-series-s'; Profile = 'series-s'
        RunCode = 'AV-TEST-1234'; ExePath = $fakeExePath; RepoPath = $repoDir
        OutZipDir = (Join-Path $root 'zips2'); OutCopyDir = (Join-Path $root 'out2'); ScrubCli = $CliPath
    }
    Assert-True ($null -ne $res2) 'second pack returned result'
    if ($res2) { Assert-Equal "$($res2.officialZipName)" 'vodka-ss.zip' 'vodka-series-s + series-s -> vodka-ss.zip' }

    # ---- No RunCode -> no official zip ---------------------------------------------
    Write-Host "`n[no run code]"
    $res3 = Invoke-Pack @{
        RunDir = $runDir; BuildName = 'vodka-ss-2'; Profile = 'series-x'
        OutZipDir = (Join-Path $root 'zips3'); OutCopyDir = (Join-Path $root 'out3'); ScrubCli = $CliPath
    }
    Assert-True ($null -ne $res3) 'no-code pack returned result'
    if ($res3) {
        Assert-Equal "$($res3.officialError)" 'no_run_code' 'no-code officialError=no_run_code'
        Assert-True (-not (Test-Path -LiteralPath (Join-Path $root 'zips3\vodka-sx.zip'))) 'no official zip without run code'
    }

    # ---- Trio atomicity: pc-info unavailable ----------------------------------------
    Write-Host "`n[trio missing pc-info]"
    $runDirNoPc = Join-Path $root 'run-nopc'
    Copy-Item -LiteralPath $runDir -Destination $runDirNoPc -Recurse -Force
    Remove-Item -LiteralPath (Join-Path $runDirNoPc 'pc-info.json') -Force -ErrorAction SilentlyContinue
    $res4 = Invoke-Pack @{
        RunDir = $runDirNoPc; BuildName = 'vodka-ss-2'; Profile = 'series-x'
        RunCode = 'AV-TEST-1234'; ExePath = $fakeExePath; RepoPath = $repoDir
        OutZipDir = (Join-Path $root 'zips4'); OutCopyDir = (Join-Path $root 'out4')
        ScrubCli = $CliPath; SkipPcInfoGeneration = $true
    }
    Assert-True ($null -ne $res4) 'trio pack returned result'
    if ($res4) {
        Assert-Equal "$($res4.officialError)" 'trio_missing_pc_info' 'trio missing pc-info error'
        Assert-True (-not (Test-Path -LiteralPath (Join-Path $root 'zips4\vodka-sx.zip'))) 'no partial official zip when trio incomplete'
    }

    # ---- OOM + crashed pass + probe scoping ------------------------------------------
    Write-Host "`n[oom + probe scoping]"
    $runDirOom = Join-Path $root 'run-oom'
    Copy-Item -LiteralPath $runDir -Destination $runDirOom -Recurse -Force
    Write-FixtureJson ([ordered]@{ console = 'series-x'; watchdog = 'memguard tripped (test)'; failureKind = 'out_of_memory'; stoppedAtPass = 'pass3_city'; reason = 'test oom' }) (Join-Path $runDirOom 'OUT-OF-MEMORY.json')
    Write-FixtureJson ([ordered]@{ name = 'pass3_city'; status = 'CRASHED'; exitCode = -1073741819; reachedWorld = $false; elapsedSec = 30.0; reason = 'crashed (test)'; started = '2026-12-19T12:05:00' }) (Join-Path $runDirOom 'pass3_status.json')
    Write-FixtureJson ([ordered]@{ name = 'pass3_city'; status = 'CRASHED'; exitCode = -1073741819; reachedWorld = $false; elapsedSec = 10.0; reason = 'probe crashed (test)' }) (Join-Path $runDirOom 'pass3_probe1_status.json')
    Write-FixtureJson (New-Metrics 'pass3_city' 12.0 80.0 200.0 100 1000 1000) (Join-Path $runDirOom 'metrics_pass3_probe1.json')
    # Sparse PresentMon: frames in seconds 0-1, a 7-second gap, then more
    # frames. The gap must count as exactly one freeze.
    $sparseLines = @('TimeInMs,MsBetweenPresents')
    for ($i = 0; $i -lt 120; $i++) { $sparseLines += ('{0},16.7' -f ($i * 16)) }
    for ($i = 0; $i -lt 120; $i++) { $sparseLines += ('{0},16.7' -f (9000 + $i * 16)) }
    ($sparseLines -join "`r`n") | Set-Content -LiteralPath (Join-Path $runDirOom 'presentmon_pass3.csv') -Encoding utf8
    $res5 = Invoke-Pack @{
        RunDir = $runDirOom; BuildName = 'vodka-ss-2'; Profile = 'series-x'
        RunCode = 'AV-TEST-1234'; ExePath = $fakeExePath; RepoPath = $repoDir
        OutZipDir = (Join-Path $root 'zips5'); OutCopyDir = (Join-Path $root 'out5'); ScrubCli = $CliPath
    }
    Assert-True ($null -ne $res5 -and "$($res5.status)" -eq 'ok') 'oom pack ok'
    $extract5 = Join-Path $root 'extract5'
    [IO.Compression.ZipFile]::ExtractToDirectory((Join-Path $root 'zips5\vodka-sx.zip'), $extract5)
    Assert-True (Test-Path -LiteralPath (Join-Path $extract5 'OUT-OF-MEMORY.json')) 'OUT-OF-MEMORY.json included when OOM'
    $oomOw = Get-Content -LiteralPath (Join-Path $extract5 'openworld.json') -Raw | ConvertFrom-Json
    Assert-True ([bool]$oomOw.crashed -and -not [bool]$oomOw.reached_world) 'crashed pass summary crashed=true reached_world=false'
    Assert-Equal "$($oomOw.freezes)" '1' 'sparse-second gap counts as one freeze'
    Assert-True (Test-Path -LiteralPath (Join-Path $extract5 'probes\pass3_probe1_status.json')) 'probe status scoped under probes\'
    Assert-True (Test-Path -LiteralPath (Join-Path $extract5 'probes\metrics_pass3_probe1.json')) 'probe metrics scoped under probes\'
    $topNames = @(Get-ChildItem -LiteralPath $extract5 -File | ForEach-Object { $_.Name })
    Assert-True (-not (@($topNames | Where-Object { $_ -match 'probe' }).Count)) 'no probe files at zip top level'

    # ---- Malformed RunCode throws (pack + runner) --------------------------------------
    Write-Host "`n[malformed run code]"
    $packThrew = $false
    try {
        & $PackPath -RunDir $runDir -BuildName 'vodka' -Profile 'series-x' -RunCode 'not-a-code' -ScrubCli $CliPath | Out-Null
    } catch { $packThrew = ("$($_.Exception.Message)" -match 'Malformed run code') }
    Assert-True $packThrew 'pack_official throws on malformed RunCode'

    $packThrewPlaceholder = $false
    try {
        & $PackPath -RunDir $runDir -BuildName 'vodka' -Profile 'series-x' -RunCode 'AV-XXXX-XXXX' -ScrubCli $CliPath | Out-Null
    } catch { $packThrewPlaceholder = ("$($_.Exception.Message)" -match 'Malformed run code') }
    Assert-True $packThrewPlaceholder 'pack_official throws on placeholder RunCode'

    $runnerThrew = $false
    try {
        & $RunnerPath -ExePath (Join-Path $root 'does-not-exist.exe') -RunCode 'zz' 2>$null | Out-Null
    } catch { $runnerThrew = ("$($_.Exception.Message)" -match 'Malformed -RunCode') }
    Assert-True $runnerThrew 'run_fairbench throws on malformed RunCode before exe validation'

    # ---- Runner integration is additive-only (static, no game launch) -------------------
    Write-Host "`n[runner static integration]"
    $runnerText = Get-Content -LiteralPath $RunnerPath -Raw
    Assert-True (($runnerText -match '\[void\]\(Copy-BuildInfoToStage \$stageRoot \$BuildInfoPath \$BuildInfoHint\)') -and ($runnerText -match 'Build-FairBenchResultZip -RunDir \$runDir -StageDir \$stageZipDir -ZipPath \$tmpZip -LimitMB 20 -BuildInfoPath \$buildInfoPath -BuildInfoHint \$buildInfoHint')) 'FairBench zip still stages build-info.json unconditionally (helper-based staging, Lane K manifest-first counts it)'
    Assert-True ($runnerText -match 'if \(\$RunCode\) \{\s*\r?\n\s*try \{\s*\r?\n\s*\$packScript') 'official leg guarded by -RunCode'
    Assert-True ($runnerText -match 'officialError.*no_run_code') 'no-code .ready officialError=no_run_code'
    Assert-True ($runnerText -match "Write-Output `"FAIRBENCH_OFFICIAL_ZIP=") 'FAIRBENCH_OFFICIAL_ZIP emitted on success path'
    Assert-True ($runnerText -match '\$fairObj\[.console.\]') 'fair.json console alias present'
    Assert-True ($runnerText -match '\$fairObj\[.fps.\]') 'fair.json fps alias present'

} finally {
    Write-Host ""
    if ($script:Failures.Count -eq 0) {
        Write-Host "ALL $($script:Passes) ASSERTIONS PASSED" -ForegroundColor Green
        Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
    } else {
        Write-Host "$($script:Failures.Count) FAILURES (kept fixture root for inspection: $root)" -ForegroundColor Red
        foreach ($f in $script:Failures) { Write-Host "  - $f" }
        exit 1
    }
}
