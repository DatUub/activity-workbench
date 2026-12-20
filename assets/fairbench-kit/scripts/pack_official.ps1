<#
.SYNOPSIS
  Official result packer for FairBench-Kit (Gap 4): metadata + <build>-ss/-sx zip.

.DESCRIPTION
  Builds the official-shaped result zip from an existing FairBench run
  directory: normalizes build-info.json, copies run-info.json / pc-info.json,
  generates site.json and the expanded official pass summaries, includes
  logs, OUT-OF-MEMORY.json when present, and any screenshots/sheets found in
  the run dir (PNG re-encoded to JPEG, metadata stripped by the re-save).

  Trio atomicity: the official zip is produced ONLY when run-info (a valid
  -RunCode or an existing run-info.json), pc-info.json and build-info.json
  are all available. Otherwise the script writes nothing and reports the
  skip in its result JSON -- never a partial official zip.

  Shrink loop: images are re-encoded at decreasing width/quality steps
  (sheet_* images at 2x step width), each candidate zip is scrubbed in place
  (activity-workbench-cli scrub --include-screenshots) BEFORE its size is
  measured, and the first scrubbed candidate at or under -LimitMB wins.
  Scrub failure is fail-closed: no official zip is mirrored anywhere.

  The script prints exactly one result JSON object (last stdout line) with
  keys status, officialZipName, officialZipPath, officialOutZipPath,
  officialSha256, officialSizeBytes, officialError. Progress goes to the
  host stream. It never launches the game, so the synthetic harness can
  call it directly.

  Divergence from the official pack-all design (documented in README):
  game-log window collection from local app-data dirs is NOT done here --
  only the runner's own logs ship. Raw PresentMon CSVs and data_* staging
  dirs are excluded.
#>
# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$RunDir,
    [string]$BuildName = '',
    [ValidateSet('series-s', 'series-x', '')][string]$Profile = '',
    [string]$RunCode = '',
    [string]$ExePath = '',
    [string]$RepoPath = '',
    # Resolved sibling build-info path (the runner passes $buildInfoPath).
    [string]$BuildInfoPath = '',
    # Delivery dirs. Empty defaults to <kit>\zips and <kit>\out.
    [string]$OutZipDir = '',
    [string]$OutCopyDir = '',
    [string]$ScrubCli = '',
    [double]$LimitMB = 20,
    [switch]$NoScrub,
    # Test hook: do not fill a missing pc-info.json via scripts\pc_info.ps1.
    [switch]$SkipPcInfoGeneration
)

$ErrorActionPreference = 'Continue'
try { Import-Module Microsoft.PowerShell.Utility -ErrorAction Stop } catch { }
$Inv = [Globalization.CultureInfo]::InvariantCulture
$script:KitRoot = Split-Path -Parent $PSScriptRoot

function Get-Prop($Obj, [string[]]$Names) {
    if ($null -eq $Obj) { return $null }
    foreach ($n in $Names) {
        if ($Obj -is [System.Collections.IDictionary]) {
            if ($Obj.Contains($n)) { return $Obj[$n] }
        } else {
            $p = $Obj.PSObject.Properties[$n]
            if ($p) { return $p.Value }
        }
    }
    return $null
}

function Test-RunCodeShape([string]$Code) {
    if (-not $Code) { return $false }
    $upper = $Code.Trim().ToUpperInvariant()
    if ($upper -in @('AV-XXXX-XXXX', 'AV-7K3Q-9M2P')) { return $false }
    return ($upper -match '^AV-(?:[0-9A-F]{16}|[A-Z0-9]{4}-[A-Z0-9]{4})$')
}

function Get-BaseBuildName([string]$Name) {
    if (-not $Name) { return '' }
    return ((("$Name" -replace '-(ss|sx)(-[^-]+)?$', '') -replace '-series-[sx]$', ''))
}

function Get-OfficialZipName([string]$Name, [string]$Prof) {
    $base = (Get-BaseBuildName $Name) -replace '[^A-Za-z0-9._-]', '_'
    $base = $base.ToLowerInvariant()
    $scriptSuffix = if ($Prof -eq 'series-x') { 'sx' } else { 'ss' }
    return "$base-$scriptSuffix.zip"
}

function Read-JsonFile([string]$Path) {
    if (-not $Path -or -not (Test-Path -LiteralPath $Path)) { return $null }
    try { return (Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json) } catch { return $null }
}

function Write-StageJson($Obj, [string]$Path, [int]$Depth = 6) {
    $parent = Split-Path -Parent $Path
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    $json = $Obj | ConvertTo-Json -Depth $Depth
    if ($null -eq $json) { $json = '{}' }
    Set-Content -LiteralPath $Path -Value $json -Encoding utf8
}

function Get-GitValue([string]$Repo, [string[]]$GitArgs) {
    if (-not $Repo -or -not (Test-Path -LiteralPath $Repo)) { return '' }
    try {
        $v = & git -C $Repo @GitArgs 2>$null
        if ($LASTEXITCODE -eq 0 -and $v) { return (("$v" -join "`n").Trim().Split("`n")[0].Trim()) }
    } catch { }
    return ''
}

function Parse-DoubleVal($Value, [double]$Fallback) {
    $d = 0.0
    if ([double]::TryParse(("$Value"), [Globalization.NumberStyles]::Float, $Inv, [ref]$d)) { return $d }
    return $Fallback
}

function Get-HwCsvStats([string]$HwCsvPath) {
    # avgRamMb = mean process_ws_mb; timeline points = every 5th row.
    $result = [ordered]@{ avgWsMb = $null; points = @() }
    if (-not $HwCsvPath -or -not (Test-Path -LiteralPath $HwCsvPath)) { return $result }
    try {
        $rows = @(Import-Csv -LiteralPath $HwCsvPath -ErrorAction Stop)
        $wsVals = @()
        foreach ($r in $rows) {
            $ws = Parse-DoubleVal $r.process_ws_mb -1
            if ($ws -ge 0) { $wsVals += $ws }
        }
        if ($wsVals.Count -gt 0) {
            $result.avgWsMb = [math]::Round((($wsVals | Measure-Object -Average).Average), 2)
        }
        $points = New-Object System.Collections.Generic.List[object]
        for ($i = 0; $i -lt $rows.Count; $i += 5) {
            $r = $rows[$i]
            $elapsed = Parse-DoubleVal $r.elapsed_s 0
            $mins = [int][math]::Floor($elapsed / 60)
            $secs = [int]($elapsed - ($mins * 60))
            $vram = Parse-DoubleVal $r.dedicated_vram_mb -1
            $ws = Parse-DoubleVal $r.process_ws_mb -1
            $points.Add([ordered]@{
                t      = ('{0}:{1:00}' -f $mins, $secs)
                vramGb = $(if ($vram -ge 0) { [math]::Round($vram / 1024, 2) } else { $null })
                ramGb  = $(if ($ws -ge 0) { [math]::Round($ws / 1024, 2) } else { $null })
            })
        }
        $result.points = @($points.ToArray())
    } catch { }
    return $result
}

function Get-FreezesDrops([string]$PmCsvPath, $MedianMs) {
    # freezes: runs of >=5 one-second buckets under 1 fps (official definition).
    # drops: entries into frames slower than 2x median. $null without data.
    $result = [ordered]@{ freezes = $null; drops = $null }
    if (-not $PmCsvPath -or -not (Test-Path -LiteralPath $PmCsvPath)) { return $result }
    try {
        $sr = New-Object IO.StreamReader($PmCsvPath, [Text.Encoding]::UTF8, $true)
        try {
            $header = $sr.ReadLine()
            if (-not $header) { return $result }
            $cols = $header -split ','
            $idx = @{}
            for ($i = 0; $i -lt $cols.Count; $i++) { $idx[$cols[$i].Trim()] = $i }
            $iPresents = if ($idx.ContainsKey('MsBetweenPresents')) { $idx['MsBetweenPresents'] } elseif ($idx.ContainsKey('FrameTime')) { $idx['FrameTime'] } else { -1 }
            $iTime = if ($idx.ContainsKey('TimeInMs')) { $idx['TimeInMs'] } else { -1 }
            if ($iPresents -lt 0) { return $result }
            $framesMs = New-Object System.Collections.Generic.List[double]
            $buckets = @{}
            while (($line = $sr.ReadLine()) -ne $null) {
                $parts = $line -split ','
                if ($parts.Count -le $iPresents) { continue }
                $ft = Parse-DoubleVal $parts[$iPresents] -1
                if ($ft -le 0) { continue }
                $framesMs.Add($ft)
                if ($iTime -ge 0 -and $parts.Count -gt $iTime) {
                    $tms = Parse-DoubleVal $parts[$iTime] -1
                    if ($tms -ge 0) {
                        $sec = [int][math]::Floor($tms / 1000)
                        if ($buckets.ContainsKey($sec)) { $buckets[$sec]++ } else { $buckets[$sec] = 1 }
                    }
                }
            }
            if ($null -ne $MedianMs -and [double]$MedianMs -gt 0) {
                $thresh = 2.0 * [double]$MedianMs
                $drops = 0; $inDrop = $false
                foreach ($ft in $framesMs) {
                    if ($ft -gt $thresh) { if (-not $inDrop) { $drops++; $inDrop = $true } }
                    else { $inDrop = $false }
                }
                $result.drops = $drops
            }
            if ($buckets.Count -gt 0) {
                # Seconds with no bucket entry have zero frames: iterate the
                # full span so empty seconds count towards a freeze run.
                $secMin = [int](($buckets.Keys | Measure-Object -Minimum).Minimum)
                $secMax = [int](($buckets.Keys | Measure-Object -Maximum).Maximum)
                $freezes = 0; $runLen = 0
                for ($s = $secMin; $s -le $secMax; $s++) {
                    $cnt = if ($buckets.ContainsKey($s)) { [int]$buckets[$s] } else { 0 }
                    if ($cnt -lt 1) { $runLen++ } else { $runLen = 0 }
                    if ($runLen -ge 5) { $freezes++; $runLen = 0 }
                }
                $result.freezes = $freezes
            }
        } finally { $sr.Close() }
    } catch { }
    return $result
}

function Get-PassInventory([string]$Dir) {
    $byIndex = @{}
    foreach ($f in @(Get-ChildItem -LiteralPath $Dir -File -ErrorAction SilentlyContinue)) {
        if ($f.Name -match '^pass(\d+)_status\.json$') {
            $i = [int]$Matches[1]
            if (-not $byIndex.ContainsKey($i)) { $byIndex[$i] = [ordered]@{ index = $i; name = "pass$i"; statusObj = $null; metricsObj = $null; hwCsv = ''; pmCsv = '' } }
            $byIndex[$i].statusObj = Read-JsonFile $f.FullName
            if ($byIndex[$i].statusObj -and $byIndex[$i].statusObj.name) { $byIndex[$i].name = [string]$byIndex[$i].statusObj.name }
        } elseif ($f.Name -match '^metrics_pass(\d+)\.json$') {
            $i = [int]$Matches[1]
            if (-not $byIndex.ContainsKey($i)) { $byIndex[$i] = [ordered]@{ index = $i; name = "pass$i"; statusObj = $null; metricsObj = $null; hwCsv = ''; pmCsv = '' } }
            $byIndex[$i].metricsObj = Read-JsonFile $f.FullName
            if ($byIndex[$i].metricsObj -and $byIndex[$i].metricsObj.pass -and $byIndex[$i].name -eq "pass$i") { $byIndex[$i].name = [string]$byIndex[$i].metricsObj.pass }
        }
    }
    $list = @()
    foreach ($i in @($byIndex.Keys | Sort-Object)) {
        $e = $byIndex[$i]
        $hw = Join-Path $Dir "hw_telemetry_pass$i.csv"
        $pm = Join-Path $Dir "presentmon_pass$i.csv"
        $e.hwCsv = if (Test-Path -LiteralPath $hw) { $hw } else { '' }
        $e.pmCsv = if (Test-Path -LiteralPath $pm) { $pm } else { '' }
        $e.hwStats = Get-HwCsvStats $e.hwCsv
        $list += $e
    }
    return $list
}

function Select-PassEntry($Inventory, [string]$Kind) {
    if (-not $Inventory -or @($Inventory).Count -eq 0) { return $null }
    $meas = @($Inventory | Where-Object { $null -ne $_.statusObj -or $null -ne $_.metricsObj })
    if ($Kind -eq 'openworld') {
        $exact = @($meas | Where-Object { $_.name -eq 'openworld' })
        if ($exact.Count) { return $exact[0] }
        $pref = @($meas | Where-Object { $_.name -match '^openworld' -and $_.name -notmatch 'rtoff|warm' })
        if ($pref.Count) { return $pref[0] }
        $city = @($meas | Where-Object { $_.name -eq 'pass3_city' })
        if ($city.Count) { return $city[0] }
        $i3 = @($meas | Where-Object { $_.index -eq 3 })
        if ($i3.Count) { return $i3[0] }
        $i1 = @($meas | Where-Object { $_.index -eq 1 })
        if ($i1.Count) { return $i1[0] }
        if ($meas.Count) { return $meas[0] }
        return $null
    }
    if ($Kind -eq 'prologue') {
        $p = @($meas | Where-Object { $_.name -match 'prologue' -and $_.name -notmatch 'warm' })
        if ($p.Count) { return $p[0] }
        $i0 = @($meas | Where-Object { $_.index -eq 0 })
        if ($i0.Count) { return $i0[0] }
        return $null
    }
    if ($Kind -eq 'rtoff') {
        $p = @($meas | Where-Object { $_.name -match 'rtoff' })
        if ($p.Count) { return $p[0] }
        return $null
    }
    return $null
}

function Get-FrameTimeSource($MetricsObj) {
    $pm = if ($MetricsObj) { Get-Prop $MetricsObj @('presentmon') } else { $null }
    if ($pm -and (Get-Prop $pm @('present')) -eq $true) { return 'presentmon (MsBetweenPresents)' }
    return 'none: no PresentMon frames'
}

function New-OfficialPassSummary($Entry, [string]$Tag, [string]$Code, [string]$Prof) {
    $st = $Entry.statusObj
    $mj = $Entry.metricsObj
    $pm = if ($mj) { Get-Prop $mj @('presentmon') } else { $null }
    $hw = if ($mj) { Get-Prop $mj @('hardware') } else { $null }
    $stStatus = if ($st) { [string](Get-Prop $st @('status')) } else { '' }
    $crashedSet = @('CRASHED', 'HUNG_TIMEOUT', 'SETUP_FAILED', 'PARITY_FAILED', 'OUT_OF_MEMORY')
    $isCrashed = ($stStatus -in $crashedSet)
    $exitCode = if ($st) { Get-Prop $st @('exitCode') } else { $null }
    $end = if ($stStatus -eq 'COMPLETED') { 'time' }
           elseif ($isCrashed) { if ($null -ne $exitCode) { "exited code $exitCode" } else { 'crashed' } }
           elseif ($st) { $r = [string](Get-Prop $st @('reason')); if ($r) { $r } else { $stStatus } }
           else { '' }
    $reached = if ($st) { [bool](Get-Prop $st @('reachedWorld')) } else { $false }
    $elapsed = if ($st) { Parse-DoubleVal (Get-Prop $st @('elapsedSec')) 0 } else { 0 }
    $fd = Get-FreezesDrops $Entry.pmCsv $(if ($pm) { Get-Prop $pm @('medianMs') } else { $null })
    $stutter = if ($pm) { Get-Prop $pm @('stutter') } else { $null }
    $rayLabel = if ($Entry.name -match 'rtoff') { 'lowest (rt-off)' } else { "$Prof console settings" }
    return [ordered]@{
        tag                = $Tag
        run_code           = $(if ($Code) { $Code } else { $null })
        started            = $(if ($st) { Get-Prop $st @('started') } else { $null })
        reached_world      = $reached
        crashed            = [bool]$isCrashed
        end                = $end
        exit_code          = $(if ($null -ne $exitCode) { $exitCode } else { 0 })
        samples            = $(if ($pm) { Get-Prop $pm @('totalRows') } else { $null })
        world_seconds      = $(if ($reached) { [math]::Round($elapsed) } else { 0 })
        freezes            = $fd.freezes
        avg_fps            = $(if ($pm) { Get-Prop $pm @('avgFps') } else { $null })
        median_fps         = $(if ($pm) { Get-Prop $pm @('medianFps') } else { $null })
        low1_fps           = $(if ($pm) { Get-Prop $pm @('low1Fps') } else { $null })
        min_fps            = $null
        max_fps            = $null
        drops              = $fd.drops
        avg_draws          = $null
        vram_peak_mb       = $(if ($hw) { Get-Prop $hw @('peakVramMb') } else { $null })
        vram_total_mb      = $(if ($hw) { Get-Prop $hw @('vramBudgetMb') } else { $null })
        ram_ws_peak_mb     = $(if ($hw) { Get-Prop $hw @('peakWorkingSetMb') } else { $null })
        ram_ws_avg_mb      = $(if ($Entry.hwStats) { $Entry.hwStats.avgWsMb } else { $null })
        ram_private_peak_mb = $(if ($hw) { Get-Prop $hw @('peakPrivateMb') } else { $null })
        system_commit_peak_mb = $(if ($hw) { Get-Prop $hw @('peakSystemCommitMb') } else { $null })
        free_ram_min_mb    = $(if ($hw) { Get-Prop $hw @('minFreeRamMb') } else { $null })
        vram_avg_mb        = $(if ($hw) { Get-Prop $hw @('avgVramMb') } else { $null })
        gpu_util_avg_pct   = $(if ($hw) { Get-Prop $hw @('avgGpuLoadPct') } else { $null })
        gpu_util_peak_pct  = $(if ($hw) { Get-Prop $hw @('peakGpuLoadPct') } else { $null })
        gpu_metric_source  = $(if ($hw -and (Get-Prop $hw @('present')) -eq $true) { 'hw_telemetry (collect_telemetry.ps1)' } else { $null })
        ray_tracing        = $rayLabel
        console            = $Prof
        frame_time_source  = (Get-FrameTimeSource $mj)
        total_frames       = $(if ($pm) { Get-Prop $pm @('validFrames') } else { $null })
        median_ms          = $(if ($pm) { Get-Prop $pm @('medianMs') } else { $null })
        p90_ms             = $(if ($pm) { Get-Prop $pm @('p90Ms') } else { $null })
        p95_ms             = $(if ($pm) { Get-Prop $pm @('p95Ms') } else { $null })
        p99_ms             = $(if ($pm) { Get-Prop $pm @('p99Ms') } else { $null })
        over50_ms          = $(if ($stutter) { Get-Prop $stutter @('gt50msCount') } else { $null })
        over100_ms         = $(if ($stutter) { Get-Prop $stutter @('gt100msCount') } else { $null })
        longest_ms         = $(if ($pm) { Get-Prop $pm @('maxMs') } else { $null })
        frametime_avg_fps  = $(if ($pm) { Get-Prop $pm @('avgFps') } else { $null })
        package_changes    = $null
        frame_times        = [ordered]@{
            avg_fps = $(if ($pm) { Get-Prop $pm @('avgFps') } else { $null })
            p99_ms  = $(if ($pm) { Get-Prop $pm @('p99Ms') } else { $null })
        }
    }
}

function New-OfficialSite($Main, $RtOff, [string]$Prof, [string]$Protocol) {
    $mj = $(if ($Main) { $Main.metricsObj } else { $null })
    $pm = $(if ($mj) { Get-Prop $mj @('presentmon') } else { $null })
    $hw = $(if ($mj) { Get-Prop $mj @('hardware') } else { $null })
    $stutter = $(if ($pm) { Get-Prop $pm @('stutter') } else { $null })
    $offMj = $(if ($RtOff) { $RtOff.metricsObj } else { $null })
    $offPm = $(if ($offMj) { Get-Prop $offMj @('presentmon') } else { $null })
    $offHw = $(if ($offMj) { Get-Prop $offMj @('hardware') } else { $null })
    $vramBudget = $(if ($hw) { Get-Prop $hw @('vramBudgetMb') } else { $null })
    $points = $(if ($Main -and $Main.hwStats) { @($Main.hwStats.points) } else { @() })
    return [ordered]@{
        consoleProfile  = $Prof
        standard        = 'fair test: console settings at 60 fps, shortcuts off'
        protocol        = $Protocol
        frameTime       = [ordered]@{
            source      = (Get-FrameTimeSource $mj)
            totalFrames = $(if ($pm) { Get-Prop $pm @('validFrames') } else { $null })
            medianMs    = $(if ($pm) { Get-Prop $pm @('medianMs') } else { $null })
            p90Ms       = $(if ($pm) { Get-Prop $pm @('p90Ms') } else { $null })
            p95Ms       = $(if ($pm) { Get-Prop $pm @('p95Ms') } else { $null })
            p99Ms       = $(if ($pm) { Get-Prop $pm @('p99Ms') } else { $null })
            over50Ms    = $(if ($stutter) { Get-Prop $stutter @('gt50msCount') } else { $null })
            over100Ms   = $(if ($stutter) { Get-Prop $stutter @('gt100msCount') } else { $null })
            longestMs   = $(if ($pm) { Get-Prop $pm @('maxMs') } else { $null })
        }
        memory          = [ordered]@{
            peakVramMb   = $(if ($hw) { Get-Prop $hw @('peakVramMb') } else { $null })
            avgVramMb    = $(if ($hw) { Get-Prop $hw @('avgVramMb') } else { $null })
            budgetVramMb = $vramBudget
            peakRamMb    = $(if ($hw) { Get-Prop $hw @('peakWorkingSetMb') } else { $null })
            avgRamMb     = $(if ($Main -and $Main.hwStats) { $Main.hwStats.avgWsMb } else { $null })
            privateRamMb = $(if ($hw) { Get-Prop $hw @('peakPrivateMb') } else { $null })
            commitPeakMb = $(if ($hw) { Get-Prop $hw @('peakSystemCommitMb') } else { $null })
            minFreeRamMb = $(if ($hw) { Get-Prop $hw @('minFreeRamMb') } else { $null })
        }
        rayTracing      = [ordered]@{
            mode       = $(if ($RtOff) { 'console settings vs lowest (rt-off pass)' } else { 'no rt-off pass (legacy protocol)' })
            onFps      = $(if ($pm) { Get-Prop $pm @('avgFps') } else { $null })
            offFps     = $(if ($offPm) { Get-Prop $offPm @('avgFps') } else { $null })
            onMedianMs = $(if ($pm) { Get-Prop $pm @('medianMs') } else { $null })
            offMedianMs = $(if ($offPm) { Get-Prop $offPm @('medianMs') } else { $null })
            onP99Ms    = $(if ($pm) { Get-Prop $pm @('p99Ms') } else { $null })
            offP99Ms   = $(if ($offPm) { Get-Prop $offPm @('p99Ms') } else { $null })
            onVramMb   = $(if ($hw) { Get-Prop $hw @('peakVramMb') } else { $null })
            offVramMb  = $(if ($offHw) { Get-Prop $offHw @('peakVramMb') } else { $null })
        }
        memoryTimeline  = [ordered]@{
            subtitle = 'GPU VRAM and game RAM over the measured pass (1 Hz samples, every 5th sample shown)'
            budgetGb = $(if ($null -ne $vramBudget) { [math]::Round(([double]$vramBudget) / 1024, 1) } else { $null })
            points   = @($points)
        }
    }
}

function Resolve-BuildInfoOfficial($Manifest, [string]$EffBuildName, [string]$EffExePath) {
    # Returns @{ obj = <ordered>; hadSibling = <bool> } or $null when no name
    # is available at all (trio member unavailable).
    $base = Get-BaseBuildName $EffBuildName
    if (-not $base -and -not $EffBuildName) { return $null }

    $siblingPath = ''
    if ($BuildInfoPath -and (Test-Path -LiteralPath $BuildInfoPath)) { $siblingPath = $BuildInfoPath }
    if (-not $siblingPath -and $EffExePath) {
        $exeDir = Split-Path -Parent $EffExePath
        $dirs = @($exeDir, $(if ($exeDir) { Split-Path -Parent $exeDir } else { '' }))
        $candidates = @($EffBuildName, $base) | Select-Object -Unique
        foreach ($d in $dirs) {
            if (-not $d) { continue }
            foreach ($cand in $candidates) {
                if (-not $cand) { continue }
                $p = Join-Path $d "build-info\$cand.json"
                if (Test-Path -LiteralPath $p) { $siblingPath = $p; break }
            }
            if ($siblingPath) { break }
        }
        if (-not $siblingPath) {
            foreach ($d in $dirs) {
                if (-not $d) { continue }
                $biDir = Join-Path $d 'build-info'
                if (Test-Path -LiteralPath $biDir) {
                    foreach ($f in Get-ChildItem -LiteralPath $biDir -Filter '*.json' -ErrorAction SilentlyContinue) {
                        $j = Read-JsonFile $f.FullName
                        $runExe = Get-Prop $j @('runExe')
                        if ($runExe -and (Split-Path -Leaf $EffExePath) -ieq (Split-Path -Leaf "$runExe")) { $siblingPath = $f.FullName; break }
                    }
                }
                if ($siblingPath) { break }
            }
        }
    }
    if (-not $siblingPath) {
        $runDirBi = Join-Path $RunDir 'build-info.json'
        if (Test-Path -LiteralPath $runDirBi) { $siblingPath = $runDirBi }
    }

    $gitSource = Get-GitValue $RepoPath @('remote', 'get-url', 'origin')
    $gitCommit = Get-GitValue $RepoPath @('rev-parse', 'HEAD')
    $gitVersion = Get-GitValue $RepoPath @('describe', '--tags', '--always')
    $manifestCommit = $(if ($Manifest) { [string](Get-Prop $Manifest @('commitId')) } else { '' })
    $exeStem = ''
    $manifestExe = $(if ($Manifest) { [string](Get-Prop $Manifest @('exePath')) } else { '' })
    if ($manifestExe) { $exeStem = [IO.Path]::GetFileNameWithoutExtension((Split-Path -Leaf $manifestExe)) }
    if (-not $exeStem -and $EffExePath) { $exeStem = [IO.Path]::GetFileNameWithoutExtension((Split-Path -Leaf $EffExePath)) }

    $synth = [ordered]@{
        name                = $base
        display             = $(if ($Manifest) { [string](Get-Prop $Manifest @('buildName')) } else { $EffBuildName })
        source              = $gitSource
        version             = $(if ($gitVersion) { $gitVersion } else { $manifestCommit })
        commit              = $(if ($gitCommit) { $gitCommit } else { $manifestCommit })
        family              = $(if ($Manifest) { [string](Get-Prop $Manifest @('family')) } else { '' })
        envPrefix           = $(if ($Manifest) { [string](Get-Prop $Manifest @('envPrefix')) } else { '' })
        package             = ''
        exe                 = $(if ($exeStem) { "target\release\$exeStem.exe" } else { '' })
        runExe              = ''
        launcher            = ''
        prep                = ''
        rayTracing          = ''
        noDriverProfilePatch = $false
        prefixes            = $(if ($Manifest) { @(Get-Prop $Manifest @('envPrefixes')) } else { @() })
        fairReadback        = $false
        setUp               = $(if ($Manifest) { [string](Get-Prop $Manifest @('startedUtc')) } else { '' })
    }

    if (-not $siblingPath) {
        $synth['ready'] = [bool]($synth.source -and $synth.commit)
        return @{ obj = $synth; hadSibling = $false }
    }

    $siblingObj = Read-JsonFile $siblingPath
    if ($null -eq $siblingObj) {
        $synth['ready'] = [bool]($synth.source -and $synth.commit)
        return @{ obj = $synth; hadSibling = $false }
    }
    # Sibling wins field-by-field; missing/empty official keys are filled
    # from the synthesis sources above. All sibling keys (including
    # snake_case extras the runner reads) are preserved.
    $merged = [ordered]@{}
    foreach ($prop in $siblingObj.PSObject.Properties) { $merged[$prop.Name] = $prop.Value }
    foreach ($k in @($synth.Keys)) {
        $cur = $merged[$k]
        if ($null -eq $cur -or ("$cur" -eq '' -and $synth[$k])) { $merged[$k] = $synth[$k] }
    }
    if (-not $merged.Contains('ready')) { $merged['ready'] = $true }
    return @{ obj = $merged; hadSibling = $true }
}

function Resolve-ScrubCliPath([string]$Explicit) {
    if ($Explicit -and (Test-Path -LiteralPath $Explicit)) { return $Explicit }
    if ($env:ACTIVITY_WORKBENCH_CLI -and (Test-Path -LiteralPath $env:ACTIVITY_WORKBENCH_CLI)) { return $env:ACTIVITY_WORKBENCH_CLI }
    $kitCli = Join-Path $script:KitRoot 'activity-workbench-cli.exe'
    if (Test-Path -LiteralPath $kitCli) { return $kitCli }
    foreach ($name in @('activity-workbench-cli.exe', 'activity-workbench-cli')) {
        $cmd = Get-Command $name -ErrorAction SilentlyContinue
        if ($cmd -and ($cmd.Source -or $cmd.Path)) { return $(if ($cmd.Source) { $cmd.Source } else { $cmd.Path }) }
    }
    return $null
}

function Copy-AtomicLocal([string]$Src, [string]$Dst) {
    $parent = Split-Path -Parent $Dst
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    $tmp = "$Dst.tmp-$PID"
    Copy-Item -LiteralPath $Src -Destination $tmp -Force
    Move-Item -LiteralPath $tmp -Destination $Dst -Force
}

function ConvertTo-JpegFile([string]$Src, [string]$Dst, [int]$MaxW, [int]$Quality) {
    if (-not ('System.Drawing.Image' -as [type])) { Add-Type -AssemblyName System.Drawing }
    $parent = Split-Path -Parent $Dst
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    $img = $null; $bmp = $null; $g = $null
    try {
        $img = [System.Drawing.Image]::FromFile($Src)
        $w = $img.Width; $h = $img.Height
        $newW = $w; $newH = $h
        if ($w -gt $MaxW -and $MaxW -gt 0) {
            $newW = $MaxW
            $newH = [math]::Max(1, [int][math]::Round($h * ($MaxW / [double]$w)))
        }
        $bmp = New-Object System.Drawing.Bitmap $newW, $newH
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.Clear([System.Drawing.Color]::Black)
        $g.DrawImage($img, 0, 0, $newW, $newH)
        $jpegCodec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() |
            Where-Object { $_.MimeType -eq 'image/jpeg' } | Select-Object -First 1
        $encParams = New-Object System.Drawing.Imaging.EncoderParameters 1
        $encParams.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter ([System.Drawing.Imaging.Encoder]::Quality), ([long]$Quality)
        $bmp.Save($Dst, $jpegCodec, $encParams)
    } catch {
        # Non-decodable image: fall back to a verbatim copy so nothing is lost.
        Copy-Item -LiteralPath $Src -Destination $Dst -Force
    } finally {
        if ($g) { $g.Dispose() }
        if ($bmp) { $bmp.Dispose() }
        if ($img) { $img.Dispose() }
    }
}

function Emit-Result([string]$Status, $ErrorCode, $ZipName, $ZipPath, $OutPath, $Sha, $Size) {
    $obj = [ordered]@{
        status            = $Status
        officialZipName   = $ZipName
        officialZipPath   = $ZipPath
        officialOutZipPath = $OutPath
        officialSha256    = $Sha
        officialSizeBytes = $Size
        officialError     = $ErrorCode
    }
    Write-Output ($obj | ConvertTo-Json -Compress -Depth 4)
}

# ==============================================================================
# Main
# ==============================================================================
if (-not (Test-Path -LiteralPath $RunDir -PathType Container)) {
    Emit-Result 'failed' "run_dir_missing: $RunDir" $null $null $null $null $null
    return
}
$RunDir = (Resolve-Path -LiteralPath $RunDir).Path
$manifest = Read-JsonFile (Join-Path $RunDir 'manifest.json')

$effProfile = if ($Profile) { $Profile } elseif ($manifest -and (Get-Prop $manifest @('profile'))) { [string](Get-Prop $manifest @('profile')) } else { 'series-s' }
$effBuildName = if ($BuildName) { $BuildName } elseif ($manifest -and (Get-Prop $manifest @('buildName'))) { [string](Get-Prop $manifest @('buildName')) } else { '' }
$effExePath = if ($ExePath) { $ExePath } elseif ($manifest) { [string](Get-Prop $manifest @('exePath')) } else { '' }
if (-not $RepoPath -and $manifest -and (Get-Prop $manifest @('repoPath'))) { $RepoPath = [string](Get-Prop $manifest @('repoPath')) }

# --- Trio member 1: run-info (valid run code) --------------------------------
$runInfoFileObj = Read-JsonFile (Join-Path $RunDir 'run-info.json')
$effRunCode = ''
if ($RunCode -and "$RunCode".Trim()) { $effRunCode = "$RunCode".Trim().ToUpperInvariant() }
elseif ($runInfoFileObj) { $c = Get-Prop $runInfoFileObj @('code'); if ($c) { $effRunCode = ("$c").Trim().ToUpperInvariant() } }

if ($effRunCode) {
    if (-not (Test-RunCodeShape $effRunCode)) {
        throw "Malformed run code '$effRunCode': expected AV- followed by 16 hex digits or two groups of four letters/digits; refusing to package an official result."
    }
} else {
    Write-Host 'WARNING: no run code: official zip will not be produced; results cannot go on the site via the official path.' -ForegroundColor Yellow
    Emit-Result 'skipped' 'no_run_code' $null $null $null $null $null
    return
}

# --- Trio member 2: pc-info ---------------------------------------------------
$pcInfoPath = Join-Path $RunDir 'pc-info.json'
$pcInfoObj = Read-JsonFile $pcInfoPath
if (-not $pcInfoObj -and -not $SkipPcInfoGeneration) {
    $pcInfoScript = Join-Path $PSScriptRoot 'pc_info.ps1'
    if (Test-Path -LiteralPath $pcInfoScript) {
        try {
            $pmCand = Join-Path $script:KitRoot 'tools\PresentMon.exe'
            & $pcInfoScript -OutPath $pcInfoPath -PresentMonPath $pmCand | Out-Null
        } catch { }
        $pcInfoObj = Read-JsonFile $pcInfoPath
    }
}
if (-not $pcInfoObj) {
    Write-Warning 'Official export skipped: pc-info.json unavailable (trio incomplete); no partial official zip written.'
    Emit-Result 'skipped' 'trio_missing_pc_info' $null $null $null $null $null
    return
}

# --- Trio member 3: build-info -------------------------------------------------
$buildInfoResolved = Resolve-BuildInfoOfficial $manifest $effBuildName $effExePath
if (-not $buildInfoResolved -or -not $buildInfoResolved.obj -or -not ("$($buildInfoResolved.obj.name)")) {
    Write-Warning 'Official export skipped: build-info unavailable (trio incomplete); no partial official zip written.'
    Emit-Result 'skipped' 'trio_missing_build_info' $null $null $null $null $null
    return
}
$buildInfoObj = $buildInfoResolved.obj

# --- run-info object ------------------------------------------------------------
if ($runInfoFileObj) {
    $runInfoObj = [ordered]@{}
    foreach ($prop in $runInfoFileObj.PSObject.Properties) { $runInfoObj[$prop.Name] = $prop.Value }
    $runInfoObj['code'] = $effRunCode
    if (-not $runInfoObj.Contains('kit')) { $runInfoObj['kit'] = '2026-12-19-fairbench-kit4' }
    if (-not $runInfoObj.Contains('standard')) { $runInfoObj['standard'] = 'fair test: console settings at 60 fps, shortcuts off' }
    if (-not $runInfoObj.Contains('started')) { $runInfoObj['started'] = (Get-Date).ToString('s') }
    if (-not $runInfoObj.Contains('utcOffsetMin')) { $runInfoObj['utcOffsetMin'] = [int][TimeZoneInfo]::Local.GetUtcOffset((Get-Date)).TotalMinutes }
} else {
    # Standalone fallback (the runner always writes run-info.json at start):
    # started is the pack time here, never converted from the UTC manifest.
    $runInfoObj = [ordered]@{
        code         = $effRunCode
        kit          = '2026-12-19-fairbench-kit4'
        standard     = 'fair test: console settings at 60 fps, shortcuts off'
        started      = (Get-Date).ToString('s')
        utcOffsetMin = [int][TimeZoneInfo]::Local.GetUtcOffset((Get-Date)).TotalMinutes
    }
}

# --- Metadata: pass summaries + site ---------------------------------------------
$inventory = @(Get-PassInventory $RunDir)
$mainEntry = Select-PassEntry $inventory 'openworld'
$prologueEntry = Select-PassEntry $inventory 'prologue'
$rtOffEntry = Select-PassEntry $inventory 'rtoff'
$hasOfficialName = @($inventory | Where-Object { $_.name -match '^openworld' }).Count -gt 0
$protocol = if ($hasOfficialName) { 'official' } else { 'fairbench-legacy' }
$siteObj = New-OfficialSite $mainEntry $rtOffEntry $effProfile $protocol

$summaries = [ordered]@{}
if ($prologueEntry -and ($prologueEntry.statusObj -or $prologueEntry.metricsObj)) {
    $summaries['prologue.json'] = New-OfficialPassSummary $prologueEntry 'prologue' $effRunCode $effProfile
}
if ($mainEntry -and ($mainEntry.statusObj -or $mainEntry.metricsObj)) {
    $summaries['openworld.json'] = New-OfficialPassSummary $mainEntry 'openworld' $effRunCode $effProfile
    $runAlias = New-OfficialPassSummary $mainEntry 'run' $effRunCode $effProfile
    $summaries['run.json'] = $runAlias
}
if ($rtOffEntry -and ($rtOffEntry.statusObj -or $rtOffEntry.metricsObj)) {
    $summaries['openworld-rtoff.json'] = New-OfficialPassSummary $rtOffEntry 'openworld-rtoff' $effRunCode $effProfile
}
foreach ($e in $inventory) {
    if ($e.name -match 'warm' -and ($e.statusObj -or $e.metricsObj)) {
        $warmTag = $e.name
        $summaries["$warmTag.json"] = New-OfficialPassSummary $e $warmTag $effRunCode $effProfile
    }
}

# --- Scrub CLI ---------------------------------------------------------------------
$scrubCliPath = $null
if (-not $NoScrub) {
    $scrubCliPath = Resolve-ScrubCliPath $ScrubCli
    if (-not $scrubCliPath) {
        Write-Warning 'FAILED CLOSED: activity-workbench-cli not found; refusing to deliver an unscrubbed official zip.'
        Emit-Result 'failed' 'scrub_failed' $null $null $null $null $null
        return
    }
}

$zipName = Get-OfficialZipName $effBuildName $effProfile
if (-not $OutZipDir) { $OutZipDir = Join-Path $script:KitRoot 'zips' }
if (-not $OutCopyDir) { $OutCopyDir = Join-Path $script:KitRoot 'out' }
New-Item -ItemType Directory -Force -Path $OutZipDir, $OutCopyDir | Out-Null

$genSkipTop = @('build-info.json', 'site.json') + @($summaries.Keys)
$steps = @(
    @{ maxW = 1600; q = 80 },
    @{ maxW = 1280; q = 75 },
    @{ maxW = 1024; q = 70 },
    @{ maxW = 800;  q = 60 },
    @{ maxW = 640;  q = 50 },
    @{ maxW = 480;  q = 40 }
)
$limitBytes = [double]$LimitMB * 1MB
$botLimitBytes = 32MB
$acceptedCandidate = $null
$acceptedError = $null
$workId = "official_$PID`_$([Guid]::NewGuid().ToString('N').Substring(0, 8))"
$workCacheDir = Join-Path $script:KitRoot 'cache'
New-Item -ItemType Directory -Force -Path $workCacheDir | Out-Null
$workRoot = Join-Path $workCacheDir $workId

try {
    for ($stepIdx = 0; $stepIdx -lt $steps.Count; $stepIdx++) {
        $step = $steps[$stepIdx]
        $stageDir = Join-Path $workRoot "stage-step$stepIdx"
        if (Test-Path -LiteralPath $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $stageDir, (Join-Path $stageDir 'logs') | Out-Null

        # Generated metadata first (copy loop below skips these names).
        Write-StageJson $buildInfoObj (Join-Path $stageDir 'build-info.json') 6
        Write-StageJson $siteObj (Join-Path $stageDir 'site.json') 6
        foreach ($sumName in @($summaries.Keys)) {
            Write-StageJson $summaries[$sumName] (Join-Path $stageDir $sumName) 6
        }
        if (Test-Path -LiteralPath $pcInfoPath) {
            Copy-Item -LiteralPath $pcInfoPath -Destination (Join-Path $stageDir 'pc-info.json') -Force
        } else {
            Write-StageJson $pcInfoObj (Join-Path $stageDir 'pc-info.json') 5
        }
        # Always stage the normalized run-info object (validated code wins
        # over whatever a runDir file may carry); extra file keys survive.
        Write-StageJson $runInfoObj (Join-Path $stageDir 'run-info.json') 4

        foreach ($f in @(Get-ChildItem -LiteralPath $RunDir -File -Recurse -ErrorAction SilentlyContinue)) {
            $rel = $f.FullName.Substring($RunDir.Length).TrimStart('\')
            $firstSeg = ($rel -split '\\')[0]
            if ($firstSeg -match '^data_') { continue }
            if ($firstSeg -eq 'logs') {
                if ($f.Extension -ieq '.log') {
                    Copy-Item -LiteralPath $f.FullName -Destination (Join-Path $stageDir "logs\$($f.Name)") -Force
                }
                continue
            }
            if ($f.Name -match '^presentmon.*\.csv$') { continue }
            if ($f.Extension -in @('.dmp', '.mdmp', '.etl', '.evtx', '.tmp')) { continue }
            if ($f.Name -like 'telemetry_stop*.flag') { continue }
            $isTop = (-not $rel.Contains('\'))
            if ($isTop) {
                if ($f.Name -in $genSkipTop) { continue }
                if ($f.Name -in @('run-info.json', 'pc-info.json')) { continue }
                if ($f.Name -match '_probe\d+') {
                    # Probe evidence only below probes\ : a top-level probe
                    # summary would poison the bot's crash derivation.
                    New-Item -ItemType Directory -Force -Path (Join-Path $stageDir 'probes') | Out-Null
                    Copy-Item -LiteralPath $f.FullName -Destination (Join-Path $stageDir "probes\$($f.Name)") -Force
                    continue
                }
            }
            $destRel = $rel
            if ($f.Extension -in @('.png', '.jpg', '.jpeg')) {
                $destRel = [IO.Path]::ChangeExtension($rel, '.jpg')
                $maxW = [int]$step.maxW
                if ($f.Name -match '^sheet') { $maxW = [int]$step.maxW * 2 }
                ConvertTo-JpegFile $f.FullName (Join-Path $stageDir $destRel) $maxW ([int]$step.q)
            } else {
                $destPath = Join-Path $stageDir $destRel
                $destParent = Split-Path -Parent $destPath
                if ($destParent) { New-Item -ItemType Directory -Force -Path $destParent | Out-Null }
                Copy-Item -LiteralPath $f.FullName -Destination $destPath -Force
            }
        }
        $runtimeFull = Join-Path $RunDir 'logs\runtime_full.log'
        if (Test-Path -LiteralPath $runtimeFull) {
            Copy-Item -LiteralPath $runtimeFull -Destination (Join-Path $stageDir 'queue-run.log') -Force
        }

        $candidate = Join-Path $workRoot "candidate-step$stepIdx.zip"
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::CreateFromDirectory($stageDir, $candidate, [IO.Compression.CompressionLevel]::Optimal, $false)

        if (-not $NoScrub) {
            # Scrub the candidate in place BEFORE measuring it; screenshots
            # survive only because JPEG re-encode already stripped their
            # metadata, and --include-screenshots keeps the JPEG entries.
            $scrubbed = "$candidate-scrubbed.zip"
            Remove-Item -LiteralPath $scrubbed -Force -ErrorAction SilentlyContinue
            $null = & $scrubCliPath scrub $candidate -o $scrubbed --include-screenshots
            $scrubExit = $LASTEXITCODE
            if ($scrubExit -ne 0 -or -not (Test-Path -LiteralPath $scrubbed)) {
                Remove-Item -LiteralPath $scrubbed -Force -ErrorAction SilentlyContinue
                Write-Warning "FAILED CLOSED: official candidate scrub failed (exit $scrubExit); no official zip will be mirrored."
                Emit-Result 'failed' 'scrub_failed' $null $null $null $null $null
                if (Test-Path -LiteralPath $workRoot) { Remove-Item -LiteralPath $workRoot -Recurse -Force -ErrorAction SilentlyContinue }
                return
            }
            Move-Item -LiteralPath $scrubbed -Destination $candidate -Force
        }

        $sizeBytes = (Get-Item -LiteralPath $candidate).Length
        $isLast = ($stepIdx -eq $steps.Count - 1)
        if ($sizeBytes -le $limitBytes) {
            $acceptedCandidate = $candidate
            $acceptedError = $null
            break
        }
        if ($isLast) {
            if ($sizeBytes -le $botLimitBytes) {
                $acceptedCandidate = $candidate
                $acceptedError = 'over_20mb'
                Write-Host "WARNING: official zip is over the ${LimitMB} MB target ($sizeBytes bytes) but under the bot limit; delivering with officialError=over_20mb." -ForegroundColor Yellow
            } else {
                Write-Host "WARNING: official zip exceeds the bot limit ($sizeBytes bytes); not delivering (officialError=over_bot_limit)." -ForegroundColor Yellow
                Remove-Item -LiteralPath $candidate -Force -ErrorAction SilentlyContinue
                Emit-Result 'failed' 'over_bot_limit' $null $null $null $null $null
                if (Test-Path -LiteralPath $workRoot) { Remove-Item -LiteralPath $workRoot -Recurse -Force -ErrorAction SilentlyContinue }
                return
            }
        } else {
            Write-Host "  official candidate over ${LimitMB} MB at step $stepIdx ($sizeBytes bytes); retrying smaller."
            Remove-Item -LiteralPath $candidate -Force -ErrorAction SilentlyContinue
        }
    }

    if (-not $acceptedCandidate -or -not (Test-Path -LiteralPath $acceptedCandidate)) {
        Emit-Result 'failed' 'over_bot_limit' $null $null $null $null $null
        return
    }

    $finalZipPath = Join-Path $OutZipDir $zipName
    $finalOutPath = Join-Path $OutCopyDir $zipName
    if (Test-Path -LiteralPath $finalZipPath) {
        Write-Host "  official zip name collision: overwriting existing $zipName (.ready sha/size record the overwrite)." -ForegroundColor Yellow
    }
    Copy-AtomicLocal $acceptedCandidate $finalZipPath
    Copy-AtomicLocal $acceptedCandidate $finalOutPath
    $sha = (Get-FileHash -LiteralPath $finalZipPath -Algorithm SHA256).Hash
    $len = (Get-Item -LiteralPath $finalZipPath).Length
    Emit-Result 'ok' $acceptedError $zipName $finalZipPath $finalOutPath $sha $len
} catch {
    Write-Warning "Official export failed: $($_.Exception.Message)"
    Emit-Result 'failed' "$($_.Exception.Message)" $null $null $null $null $null
} finally {
    if (Test-Path -LiteralPath $workRoot) { Remove-Item -LiteralPath $workRoot -Recurse -Force -ErrorAction SilentlyContinue }
}
