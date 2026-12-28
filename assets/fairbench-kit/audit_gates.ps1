<#
.SYNOPSIS
  Automated 4-Gate + Item 5 parser for fairbench-kit -> gate_receipt.json.

.DESCRIPTION
  Parses the per-pass logs, PresentMon CSVs, metrics_pass<N>.json files,
  fair.json, run_summary.json, and manifest.json into gate_receipt.json.
  The pass schedule comes from -Protocol when given, else the protocol
  stamped in manifest.json (then run_summary.json, then fair.json), else
  the legacy fairbench schedule. A manifest passSchedule, when present,
  is the schedule source of truth.

  Gates:
    G1 (Pipelines)    : Cold first-scheduled-pass window ((N being made) > 0)
                        has not_ready_skips=0, draws_and_dispatches_not_run=0,
                        zero skip warnings. Dropped/skipped draw evidence
                        (dropped per frame, dropped counts, draws skipped
                        while their pipeline is made) does not change G1
                        PASS/FAIL; it blocks clean publishable instead
                        (kit4-aligned, see logCutPolicy). The cold pass is
                        prologue-warm under official and pass0_prologue
                        under fairbench.
    G2 (RT Geometry)  : All 10s RT lines across passes (RT memory scoped to
                        the measured console passes) show refused=none/0,
                        instance_misses=0, skipped total/why_sum/geom=0,
                        remap active_miss=0, lru_evicted=0, live RT memory > 0 MiB.
    G3 (Present Sync) : waits_passed_unmet=0, forced_submissions=0, presents_waited_unmet=0,
                        100% Application frames, median Display/Present ratio in [0.97, 1.03].
                        Measured passes only (warm-ups excluded).
    G4 (Loops & Mesh) : loops_stopped=0, mesh_yz_ignored=0, indirect_dropped=0,
                        non-zero DispatchMesh / ExecuteIndirect counts in the
                        mesh scope pass (openworld official, pass3_city fairbench).
    Item 5 (FG)       : fg_enabled=false by default; when sdk_presented_frames is emitted,
                        |(sdk_presented_frames - 1) - presentmon_presented_frames| <= 1.
#>
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 ERROR890 (origin: ScikuVRC/luna-benchmark-studio); modifications Copyright (C) 2026 DatUub
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$RunDir,
    [string]$OutPath = '',
    [string]$Protocol = ''
)

$ErrorActionPreference = 'Stop'
$Inv = [Globalization.CultureInfo]::InvariantCulture

if (-not $OutPath) { $OutPath = Join-Path $RunDir 'gate_receipt.json' }

function Read-JsonSafe([string]$p) {
    if (-not $p -or -not (Test-Path -LiteralPath $p)) { return $null }
    try { return (Get-Content -LiteralPath $p -Raw -ErrorAction Stop | ConvertFrom-Json) } catch { return $null }
}

function Strip-Ansi([string]$text) {
    if (-not $text) { return '' }
    return ([regex]::Replace($text, '\x1B\[[0-9;]*[A-Za-z]', ''))
}

function Get-IntMatches([string]$text, [string]$pattern) {
    $vals = New-Object System.Collections.Generic.List[long]
    if (-not $text) { return $vals }
    foreach ($m in [regex]::Matches($text, $pattern, [Text.RegularExpressions.RegexOptions]::IgnoreCase)) {
        $raw = ($m.Groups[1].Value -replace ',', '').Trim()
        $v = 0L
        if ([long]::TryParse($raw, [Globalization.NumberStyles]::Integer, $Inv, [ref]$v)) {
            $vals.Add($v)
        }
    }
    return $vals
}

function Get-DoubleMatches([string]$text, [string]$pattern) {
    $vals = New-Object System.Collections.Generic.List[double]
    if (-not $text) { return $vals }
    foreach ($m in [regex]::Matches($text, $pattern, [Text.RegularExpressions.RegexOptions]::IgnoreCase)) {
        $raw = ($m.Groups[1].Value -replace ',', '').Trim()
        $v = 0.0
        if ([double]::TryParse($raw, [Globalization.NumberStyles]::Float, $Inv, [ref]$v)) {
            $vals.Add($v)
        }
    }
    return $vals
}

$manifestJson = Read-JsonSafe (Join-Path $RunDir 'manifest.json')
$fairJson    = Read-JsonSafe (Join-Path $RunDir 'fair.json')
$summaryJson = Read-JsonSafe (Join-Path $RunDir 'run_summary.json')

$Protocol = "$Protocol".Trim().ToLowerInvariant()
if ($Protocol -eq '') {
    foreach ($protocolCandidate in @($manifestJson, $summaryJson, $fairJson)) {
        if ($protocolCandidate -and $protocolCandidate.PSObject.Properties['protocol'] -and "$($protocolCandidate.protocol)".Trim()) {
            $Protocol = "$($protocolCandidate.protocol)".Trim().ToLowerInvariant()
            break
        }
    }
}
if ($Protocol -eq '') { $Protocol = 'fairbench' }
if ($Protocol -notin @('official', 'fairbench')) { throw "Unknown protocol '$Protocol'. Valid values: official, fairbench, or empty for auto-detect." }

$passSpecs = @()
if ($manifestJson -and $manifestJson.PSObject.Properties['passSchedule'] -and @($manifestJson.passSchedule).Count -gt 0) {
    foreach ($scheduleEntry in @($manifestJson.passSchedule)) {
        $entryMeasured = if ($scheduleEntry.PSObject.Properties['measured']) { [bool]$scheduleEntry.measured } else { $true }
        $entryRtMode = if ($scheduleEntry.PSObject.Properties['rtMode']) { [string]$scheduleEntry.rtMode } else { 'console' }
        $entryInputMode = if ($scheduleEntry.PSObject.Properties['inputMode']) { [string]$scheduleEntry.inputMode } else { '' }
        $passSpecs += [pscustomobject]@{ index = [int]$scheduleEntry.index; name = [string]$scheduleEntry.name; measured = $entryMeasured; rtMode = $entryRtMode; inputMode = $entryInputMode }
    }
} elseif ($Protocol -eq 'official') {
    $passSpecs = @(
        [pscustomobject]@{ index = 0; name = 'prologue-warm'; measured = $false; rtMode = 'console'; inputMode = 'prologue' },
        [pscustomobject]@{ index = 1; name = 'openworld-warm'; measured = $false; rtMode = 'console'; inputMode = 'openworld' },
        [pscustomobject]@{ index = 2; name = 'prologue'; measured = $true; rtMode = 'console'; inputMode = 'prologue' },
        [pscustomobject]@{ index = 3; name = 'openworld'; measured = $true; rtMode = 'console'; inputMode = 'openworld' },
        [pscustomobject]@{ index = 4; name = 'openworld-rtoff'; measured = $true; rtMode = 'low'; inputMode = 'openworld' }
    )
} else {
    $passSpecs = @(
        [pscustomobject]@{ index = 0; name = 'pass0_prologue'; measured = $true; rtMode = 'console'; inputMode = 'prologue_legacy' },
        [pscustomobject]@{ index = 1; name = 'pass1_save1'; measured = $true; rtMode = 'console'; inputMode = 'cycle' },
        [pscustomobject]@{ index = 2; name = 'pass2_save2'; measured = $true; rtMode = 'console'; inputMode = 'cycle' },
        [pscustomobject]@{ index = 3; name = 'pass3_city'; measured = $true; rtMode = 'console'; inputMode = 'city' }
    )
}

$logsDir = Join-Path $RunDir 'logs'
if (-not (Test-Path -LiteralPath $logsDir)) { $logsDir = $RunDir }

$passData = [ordered]@{}
$allLogsCombined = New-Object System.Text.StringBuilder

foreach ($ps in $passSpecs) {
    $idx = $ps.index
    $logCandidates = @(
        (Join-Path $logsDir "runtime_pass$idx.log"),
        (Join-Path $RunDir "runtime_pass$idx.log")
    )
    $logPath = $logCandidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    $rawText = if ($logPath) { Strip-Ansi ([IO.File]::ReadAllText($logPath)) } else { '' }
    if ($rawText) { [void]$allLogsCombined.AppendLine($rawText) }

    $metrics = Read-JsonSafe (Join-Path $RunDir "metrics_pass$idx.json")
    $status  = Read-JsonSafe (Join-Path $RunDir "pass${idx}_status.json")
    $passData[$ps.name] = [ordered]@{
        index   = $idx
        name    = $ps.name
        logPath = $logPath
        logText = $rawText
        metrics = $metrics
        status  = $status
    }
}

$combinedLog = $allLogsCombined.ToString()

$measuredLogBuilder = New-Object System.Text.StringBuilder
$consoleRtLogBuilder = New-Object System.Text.StringBuilder
foreach ($ps in $passSpecs) {
    $specLogText = $passData[$ps.name].logText
    if (-not $specLogText) { continue }
    if ($ps.measured) { [void]$measuredLogBuilder.AppendLine($specLogText) }
    if ($ps.measured -and $ps.rtMode -ne 'low') { [void]$consoleRtLogBuilder.AppendLine($specLogText) }
}
$measuredLog = $measuredLogBuilder.ToString()
$consoleRtLog = $consoleRtLogBuilder.ToString()

# ==============================================================================
# G1: Pipelines (cold first-scheduled-pass window focus + all passes check)
# ==============================================================================
$coldSpec = $passSpecs[0]
$coldScopeName = [string]$coldSpec.name
$p0Text = $passData[$coldScopeName].logText
$cacheCleanInfo = if ($fairJson -and $fairJson.PSObject.Properties['cacheClean']) { $fairJson.cacheClean } else { $null }
$coldWipeApplicable = $true
$coldWipeNotApplicableReason = ''
# Official mode only: a skipped wipe or a wipe before a later pass means
# the being-made counters came from a warm cache and must not PASS G1.
# Fairbench keeps the legacy audit behaviour byte for byte here. The
# recorded clancy 4x90 run used -SkipColdCacheWipe and its G1 PASS is the
# regression anchor, so the legacy path ignores the skipped flag.
if ($Protocol -eq 'official' -and $cacheCleanInfo) {
    if ($cacheCleanInfo.PSObject.Properties['skipped'] -and [bool]$cacheCleanInfo.skipped) {
        $coldWipeApplicable = $false
        $coldWipeNotApplicableReason = 'the cold cache wipe was skipped for this run'
    } elseif ($cacheCleanInfo.PSObject.Properties['firstPass'] -and "$($cacheCleanInfo.firstPass)".Trim() -and "$($cacheCleanInfo.firstPass)".Trim() -ne $coldScopeName) {
        $coldWipeApplicable = $false
        $coldWipeNotApplicableReason = "the cold wipe happened before $($cacheCleanInfo.firstPass), not before the cold-scope pass $coldScopeName (subset run starting warm)"
    }
}
$g1BeingMadeP0 = Get-IntMatches $p0Text '(?:pipelines\s+being\s+made|(\d+)\s+(?:pipelines\s+)?being\s+made)'
# Handle both "N pipelines being made" and "(N being made)"
$g1BeingMadeP0Alt = Get-IntMatches $p0Text '(\d+)\s+(?:pipelines\s+)?being\s+made'
$beingMadeListP0 = @($g1BeingMadeP0Alt | Where-Object { $_ -gt 0 })
$p0ColdWindowObserved = ($beingMadeListP0.Count -gt 0) -or ([regex]::IsMatch($p0Text, '(?i)made_without_blob=[1-9]\d*|created_without_blob=[1-9]\d*|made=[1-9]\d*'))
$beingMadeMaxP0 = if ($g1BeingMadeP0Alt.Count) { ($g1BeingMadeP0Alt | Measure-Object -Maximum).Maximum } else { 0 }

$g1NotReadyP0   = Get-IntMatches $p0Text 'not_ready_skips[=:\s]+(\d+)'
$g1SinceStartP0 = Get-IntMatches $p0Text 'not_ready_skips=\d+\s*\(since start (\d+)\)'
$g1DrawsNotRunP0 = Get-IntMatches $p0Text 'draws(?:_and_dispatches)?_not_run[=:\s]+(\d+)|draws and dispatches not run[=:\s]+(\d+)'
$g1DrawsNotRunP0List = New-Object System.Collections.Generic.List[long]
foreach ($m in [regex]::Matches($p0Text, '(?i)(?:draws_and_dispatches_not_run|draws and dispatches not run)[=:\s]+(\d+)')) {
    $g1DrawsNotRunP0List.Add([long]$m.Groups[1].Value)
}
$g1DroppedFrameP0 = Get-DoubleMatches $p0Text 'dropped per frame:\s*([0-9.]+)\s+without a host pipeline'
$g1DroppedP0      = Get-IntMatches $p0Text '(?:pipelines\s+being\s+made[^\r\n]*dropped|(?<!indirect_)dropped)[=:\s]+(\d+)'
# Check all passes for skip warnings
$g1SkipWarnPatterns = @(
    'dropped without a wait',
    'pipeline.*wait.*timeout',
    'wait budget.*exceeded',
    'automatically skipped.*pipeline',
    '[A-Z0-9_]+_LEAVE_OUT|LEAVE_OUT.*active',
    'host pipeline refused'
)
$g1SkipWarnings = @()
foreach ($pat in $g1SkipWarnPatterns) {
    $hits = [regex]::Matches($combinedLog, "(?im)^.*$pat.*$")
    foreach ($h in $hits) { $g1SkipWarnings += $h.Value.Trim() }
}
# 19 Dec log cuts (fair\cuts.json): counted here as recorded evidence.
# They land in fair.json as shortcut_or_override findings and do not by
# themselves change G1 PASS/FAIL; the counter and skip-warning rules above
# stand. Dropped/skipped draw evidence blocks clean publishable instead
# (kit4-aligned drop policy below; the runner records shortcutDrawsFound).
$g1DrawsSkippedMadeCount = @([regex]::Matches($combinedLog, '(?i)draws skipped while their pipeline is made')).Count
$g1ScreenEffectsLeftOutCount = @([regex]::Matches($combinedLog, '(?i)vignette left out|screen effects left out.*=false')).Count

$g1NotReadyAll     = Get-IntMatches $combinedLog 'not_ready_skips[=:\s]+(\d+)'
$g1DrawsNotRunAll  = New-Object System.Collections.Generic.List[long]
foreach ($m in [regex]::Matches($combinedLog, '(?i)(?:draws_and_dispatches_not_run|draws and dispatches not run)[=:\s]+(\d+)')) {
    $g1DrawsNotRunAll.Add([long]$m.Groups[1].Value)
}
$g1DroppedFrameAll = Get-DoubleMatches $combinedLog 'dropped per frame:\s*([0-9.]+)\s+without a host pipeline'
$g1DroppedAll      = Get-IntMatches $combinedLog '(?:pipelines\s+being\s+made[^\r\n]*dropped|(?<!indirect_)dropped)[=:\s]+(\d+)'

$maxNotReady   = if ($g1NotReadyAll.Count) { ($g1NotReadyAll | Measure-Object -Maximum).Maximum } else { 0 }
$maxSinceStart = if ($g1SinceStartP0.Count) { ($g1SinceStartP0 | Measure-Object -Maximum).Maximum } else { 0 }
$maxDrawsNR    = if ($g1DrawsNotRunAll.Count) { ($g1DrawsNotRunAll | Measure-Object -Maximum).Maximum } else { 0 }
$maxDropFrame  = if ($g1DroppedFrameAll.Count) { ($g1DroppedFrameAll | Measure-Object -Maximum).Maximum } else { 0.0 }
$maxDropped    = if ($g1DroppedAll.Count) { ($g1DroppedAll | Measure-Object -Maximum).Maximum } else { 0 }

$g1CounterHits = $g1NotReadyP0.Count + $g1DrawsNotRunP0List.Count + $g1DroppedP0.Count + $g1DroppedFrameP0.Count
$g1Status = 'PASS'
$g1Reasons = @()
# Kit4-aligned drop policy: a draw dropped or skipped because its pipeline
# was still being made (dropped per frame / dropped counts, or draws
# skipped while their pipeline is made) is shortcut evidence. Per kit 4
# those are log cuts (fair.json shortcut findings, fidelity deduction), so
# they block clean publishable. They do not by themselves flip G1: the
# strict skip/no-wait counts and skip warnings still fail G1.
if ($maxNotReady -gt 0 -or $maxSinceStart -gt 0 -or $maxDrawsNR -gt 0 -or $g1SkipWarnings.Count -gt 0) {
    $g1Status = 'FAIL'
    if ($maxNotReady -gt 0 -or $maxSinceStart -gt 0) { $g1Reasons += "not_ready_skips=$maxNotReady (since_start=$maxSinceStart)" }
    if ($maxDrawsNR -gt 0) { $g1Reasons += "draws_and_dispatches_not_run=$maxDrawsNR" }
    if ($g1SkipWarnings.Count -gt 0) { $g1Reasons += "skip_warnings=$($g1SkipWarnings.Count)" }
    if ($maxDropFrame -gt 0 -or $maxDropped -gt 0) { $g1Reasons += "dropped evidence blocks clean publishable (kit4-aligned): dropped_per_frame_max=$maxDropFrame dropped=$maxDropped" }
} elseif (-not $p0Text -or $g1CounterHits -eq 0) {
    $g1Status = 'HOLD'
    $g1Reasons += "no G1 counter receipt emitted in $coldScopeName"
} elseif (-not $coldWipeApplicable) {
    $g1Status = 'HOLD'
    $g1Reasons += "cold window not applicable: $coldWipeNotApplicableReason; being-made counters from a warm cache cannot PASS G1"
} elseif (-not $p0ColdWindowObserved) {
    $g1Status = 'HOLD'
    $g1Reasons += "cold $coldScopeName (N being made > 0) window not observed"
} else {
    $g1Reasons += "cold ${coldScopeName} being_made_max=$beingMadeMaxP0, not_ready_skips=0, draws_not_run=0, warnings=0, dropped_per_frame_max=$maxDropFrame (dropped/skipped evidence blocks clean publishable), dropped=$maxDropped"
}

$g1 = [ordered]@{
    status                = $g1Status
    detail                = ($g1Reasons -join '; ')
    coldScope             = $coldScopeName
    coldWipeApplicable    = $coldWipeApplicable
    coldPass0Window       = $p0ColdWindowObserved
    coldPass0BeingMadeMax = $beingMadeMaxP0
    dropPolicy            = 'kit4-aligned: dropped/skipped draws are shortcut evidence (see logCutPolicy)'
    logCutPolicy          = '19 Dec cuts are recorded in fair.json findings; dropped/skipped draw evidence does not by itself change G1 PASS/FAIL but blocks clean publishable (shortcutDrawsFound=true, publishable=false)'
    counts                = [ordered]@{
        not_ready_skips              = $maxNotReady
        since_start_max              = $maxSinceStart
        draws_and_dispatches_not_run = $maxDrawsNR
        dropped_per_frame_max        = $maxDropFrame
        dropped                      = $maxDropped
        skip_warnings                = $g1SkipWarnings.Count
        draws_skipped_while_pipeline_made = $g1DrawsSkippedMadeCount
        screen_effects_left_out_lines = $g1ScreenEffectsLeftOutCount
        counter_lines_pass0          = $g1CounterHits
        counter_lines_cold_scope     = $g1CounterHits
    }
    warningsSample        = @($g1SkipWarnings | Select-Object -First 5)
}

# ==============================================================================
# G2: RT Geometry (10s RT lines across passes, RT memory scoped below)
# ==============================================================================
$rtLinesAll = [regex]::Matches($combinedLog, '(?im)^.*\bRT:\s*10\s*s:.*$').Count +
              [regex]::Matches($combinedLog, '(?im)^.*skipped\s+total[=:\s]+.*$').Count
$rtMemLinesAll = [regex]::Matches($combinedLog, '(?im)^.*\bRT:\s*memory:.*$').Count

# Refused: supports "refused=0", "refused = none", "refused builds=0", or nonzero/non-none
$g2RefusedBad = 0
$g2RefusedMatches = @([regex]::Matches($combinedLog, '(?i)refused(?:\s+builds)?\s*[=:]\s*([^\s,;]+)'))
foreach ($m in $g2RefusedMatches) {
    $val = $m.Groups[1].Value.Trim().ToLowerInvariant()
    if ($val -notin @('0', 'none', 'false')) { $g2RefusedBad++ }
}
$g2InstMisses = Get-IntMatches $combinedLog 'instance[_ ]misses[=:\s]+(\d+)'
$g2SkippedTot = Get-IntMatches $combinedLog 'skipped\s+total[=:\s]+(\d+)'
$g2WhySum     = Get-IntMatches $combinedLog 'why_sum[=:\s]+(\d+)'
$g2GeomSkipped = New-Object System.Collections.Generic.List[long]
$g2GeomMatches = @([regex]::Matches($combinedLog, '(?i)\bgeom[=:](\d+(?:/\d+)*)'))
$g2GeomMatchesCount = $g2GeomMatches.Count
foreach ($m in $g2GeomMatches) {
    foreach ($part in ($m.Groups[1].Value -split '/')) {
        $v = 0L; if ([long]::TryParse($part, [ref]$v)) { $g2GeomSkipped.Add($v) }
    }
}
$g2RemapActiveMiss = New-Object System.Collections.Generic.List[long]
foreach ($m in [regex]::Matches($combinedLog, '(?i)(?:remap[^\r\n]*active_miss|10s=[^\r\n]*active_miss|remap_active_misses)[=:\s]+(\d+)')) {
    $g2RemapActiveMiss.Add([long]$m.Groups[1].Value)
}
$g2LruEvicted   = Get-IntMatches $combinedLog 'lru_evicted[=:\s]+(\d+)'
$g2RtDispDrop   = Get-IntMatches $combinedLog 'dispatches_dropped_not_ready[=:\s]+(\d+)'
$g2TitleFailAlloc = Get-IntMatches $combinedLog 'title_failed_allocations[=:\s]+(\d+)'
$g2UpdNoSrc     = Get-IntMatches $combinedLog 'updates_without_source[=:\s]+(\d+)'
$g2CopyNoSrc    = Get-IntMatches $combinedLog 'copies_without_source[=:\s]+(\d+)'

# Live RT memory (> 0 MiB) is scoped to the measured console-RT passes: the
# mesh scope pass when present (openworld official, pass3_city fairbench),
# else the combined measured console logs. The rtoff pass is excluded here
# because lowest RT may legitimately approach zero RT memory, while its
# refused and miss counters above still count when present.
$meshScopeSpecName = if ($passData.Contains('openworld')) { 'openworld' } elseif ($passData.Contains('pass3_city')) { 'pass3_city' } else { [string]$passSpecs[$passSpecs.Count - 1].name }
$rtMemScopePassText = if ($passData.Contains($meshScopeSpecName)) { $passData[$meshScopeSpecName].logText } else { '' }
$rtMemScopeText = if ($rtMemScopePassText) { $rtMemScopePassText } elseif ($consoleRtLog) { $consoleRtLog } else { $combinedLog }
$rtMemScopeName = if ($rtMemScopePassText) { $meshScopeSpecName } elseif ($consoleRtLog) { 'measured_console_passes' } else { 'all_passes' }
$rtMemMbVals = New-Object System.Collections.Generic.List[double]
foreach ($pat in @('structures_mb=([\d.]+)', 'slab_mb=([\d.]+)', 'arena=\d+\s*\(([\d.]+)\s*MB\)', 'rt[_ ]?(?:mem|memory)[^\r\n]*?([\d.]+)\s*Mi?B')) {
    foreach ($v in (Get-DoubleMatches $rtMemScopeText $pat)) { $rtMemMbVals.Add($v) }
}
$rtMemMaxMb = if ($rtMemMbVals.Count) { [math]::Round(($rtMemMbVals | Measure-Object -Maximum).Maximum, 2) } else { 0.0 }

$maxInstMiss   = if ($g2InstMisses.Count) { ($g2InstMisses | Measure-Object -Maximum).Maximum } else { 0 }
$maxSkipTot    = if ($g2SkippedTot.Count) { ($g2SkippedTot | Measure-Object -Maximum).Maximum } else { 0 }
$maxWhySum     = if ($g2WhySum.Count) { ($g2WhySum | Measure-Object -Maximum).Maximum } else { 0 }
$maxGeom       = if ($g2GeomSkipped.Count) { ($g2GeomSkipped | Measure-Object -Maximum).Maximum } else { 0 }
$maxActiveMiss = if ($g2RemapActiveMiss.Count) { ($g2RemapActiveMiss | Measure-Object -Maximum).Maximum } else { 0 }
$maxLruEvicted = if ($g2LruEvicted.Count) { ($g2LruEvicted | Measure-Object -Maximum).Maximum } else { 0 }
$maxRtDispDrop = if ($g2RtDispDrop.Count) { ($g2RtDispDrop | Measure-Object -Maximum).Maximum } else { 0 }
$maxFailAlloc  = if ($g2TitleFailAlloc.Count) { ($g2TitleFailAlloc | Measure-Object -Maximum).Maximum } else { 0 }
$maxUpdNoSrc   = if ($g2UpdNoSrc.Count) { ($g2UpdNoSrc | Measure-Object -Maximum).Maximum } else { 0 }
$maxCopyNoSrc  = if ($g2CopyNoSrc.Count) { ($g2CopyNoSrc | Measure-Object -Maximum).Maximum } else { 0 }

$g2Violations = @()
if ($g2RefusedBad -gt 0) { $g2Violations += "refused_nonzero=$g2RefusedBad" }
if ($maxInstMiss -gt 0) { $g2Violations += "instance_misses=$maxInstMiss" }
if ($maxSkipTot -gt 0) { $g2Violations += "skipped_total=$maxSkipTot" }
if ($maxWhySum -gt 0) { $g2Violations += "why_sum=$maxWhySum" }
if ($maxGeom -gt 0) { $g2Violations += "geom_skipped=$maxGeom" }
if ($maxActiveMiss -gt 0) { $g2Violations += "remap_active_miss=$maxActiveMiss" }
if ($maxLruEvicted -gt 0) { $g2Violations += "lru_evicted=$maxLruEvicted" }
if ($maxRtDispDrop -gt 0) { $g2Violations += "dispatches_dropped_not_ready=$maxRtDispDrop" }
if ($maxFailAlloc -gt 0) { $g2Violations += "title_failed_allocations=$maxFailAlloc" }
if ($maxUpdNoSrc -gt 0) { $g2Violations += "updates_without_source=$maxUpdNoSrc" }
if ($maxCopyNoSrc -gt 0) { $g2Violations += "copies_without_source=$maxCopyNoSrc" }

$g2MissingCounters = @()
if ($g2RefusedMatches.Count -eq 0) { $g2MissingCounters += 'refused' }
if ($g2InstMisses.Count -eq 0) { $g2MissingCounters += 'instance_misses' }
if ($g2SkippedTot.Count -eq 0) { $g2MissingCounters += 'skipped_total' }
if ($g2WhySum.Count -eq 0) { $g2MissingCounters += 'why_sum' }
if ($g2GeomMatchesCount -eq 0) { $g2MissingCounters += 'geom' }
if ($g2RemapActiveMiss.Count -eq 0) { $g2MissingCounters += 'remap_active_miss' }
if ($g2LruEvicted.Count -eq 0) { $g2MissingCounters += 'lru_evicted' }
if ($rtMemMbVals.Count -eq 0) { $g2MissingCounters += 'live_rt_memory' }

# Hybrid evidence (owner decision 2026-12-18): mothercore hosts emit an
# RT schema whose zero-valued fields are the equivalents of the missing
# fairness counters. Record them as evidence only - G2 status is unchanged.
$g2Equiv = $null
if ($g2UpdNoSrc.Count -gt 0 -and $g2CopyNoSrc.Count -gt 0 -and $g2RtDispDrop.Count -gt 0 -and $g2TitleFailAlloc.Count -gt 0 -and $g2InstMisses.Count -gt 0) {
    $g2Equiv = [ordered]@{
        schema                         = 'mothercore-rt-v1'
        updates_without_source_max     = $maxUpdNoSrc
        copies_without_source_max      = $maxCopyNoSrc
        dispatches_dropped_not_ready_max = $maxRtDispDrop
        title_failed_allocations_max   = $maxFailAlloc
        instance_misses_max            = $maxInstMiss
        refused_bad                    = $g2RefusedBad
        rtMemoryMaxMb                  = $rtMemMaxMb
        equivalenceAllZero             = [bool]($maxUpdNoSrc -eq 0 -and $maxCopyNoSrc -eq 0 -and $maxRtDispDrop -eq 0 -and $maxFailAlloc -eq 0 -and $maxInstMiss -eq 0 -and $g2RefusedBad -eq 0)
        note                           = 'mothercore RT equivalents recorded; owner-approved equivalence rule (2026-12-19): allZero + live RT memory > 0 => G2 PASS'
    }
}

# Owner-approved equivalence PASS rule (2026-12-19, Option A): a host schema
# listed in $g2AcceptedEquiv may satisfy G2 via equivalence evidence when no
# violations exist, equivalenceAllZero is true, and live RT memory > 0 MiB.
# Hosts emitting neither fairness counters nor an accepted equivalence schema
# still read HOLD.
$g2AcceptedEquiv = @('mothercore-rt-v1')
$g2EquivPass = ($null -ne $g2Equiv) -and ($g2Equiv.schema -in $g2AcceptedEquiv) -and [bool]$g2Equiv.equivalenceAllZero -and ($rtMemMaxMb -gt 0)

$g2Status = 'PASS'
$g2Detail = ''
if ($g2Violations.Count -gt 0) {
    $g2Status = 'FAIL'
    $g2Detail = $g2Violations -join '; '
} elseif ($g2EquivPass) {
    $g2Status = 'PASS'
    $g2MissingTxt = if ($g2MissingCounters.Count -gt 0) { "missing fairness counters: $($g2MissingCounters -join ', ')" } else { 'all fairness counters present' }
    $g2Detail = "equivalence PASS (owner-approved rule 2026-12-19): schema=$($g2Equiv.schema) equivalenceAllZero=true, refused=0, instance_misses=0, dispatches_dropped_not_ready=0, title_failed_allocations=0, max_rt_mem=${rtMemMaxMb} MiB ($rtMemScopeName), rt_10s_lines=$rtLinesAll; $g2MissingTxt"
} elseif ($rtLinesAll -eq 0) {
    $g2Status = 'HOLD'
    $g2Detail = 'no RT 10s telemetry lines emitted'
} elseif ($g2MissingCounters.Count -gt 0) {
    $g2Status = 'HOLD'
    $g2Detail = "missing required RT counters: $($g2MissingCounters -join ', ')"
    if ($g2Equiv) { $g2Detail += "; equivalence evidence schema=$($g2Equiv.schema) allZero=$($g2Equiv.equivalenceAllZero) rtMem=${rtMemMaxMb} MiB - not PASS (requires allZero=true and RT memory > 0)" }
} elseif ($rtMemMaxMb -le 0) {
    $g2Status = 'HOLD'
    $g2Detail = "live RT memory <= 0 MiB in $rtMemScopeName (rt_10s_lines=$rtLinesAll)"
} else {
    $g2Detail = "rt_10s_lines=$rtLinesAll, refused=0/none, instance_misses=0, skipped=0, remap_active_miss=0, lru_evicted=0, max_rt_mem=${rtMemMaxMb} MiB ($rtMemScopeName)"
}

$g2 = [ordered]@{
    status          = $g2Status
    detail          = $g2Detail
    rt10sLines      = $rtLinesAll
    rtMemoryLines   = $rtMemLinesAll
    rtMemoryScope   = $rtMemScopeName
    rtMemoryMaxMb   = $rtMemMaxMb
    missingCounters = @($g2MissingCounters)
    mothercoreRtEquivalence = $g2Equiv
    counts          = [ordered]@{
        refused_bad                  = $g2RefusedBad
        instance_misses              = $maxInstMiss
        skipped_total                = $maxSkipTot
        why_sum                      = $maxWhySum
        geom_skipped                 = $maxGeom
        remap_active_miss            = $maxActiveMiss
        lru_evicted                  = $maxLruEvicted
        dispatches_dropped_not_ready = $maxRtDispDrop
        title_failed_allocations     = $maxFailAlloc
    }
}

# ==============================================================================
# G3: Present Sync (measured passes only; warm-ups never enter this scope)
# ==============================================================================
# A normal present count does not prove any of the three unmet counters
# were reported. Keep the evidence separate for every measured pass.
$g3Patterns = [ordered]@{
    waits_passed_unmet = '\b(?:waits_passed_unmet|unmet_waits)[=:\t ]+(\d+)\b(?!\.\d)'
    forced_submissions = '\bforced_submissions[=:\t ]+(\d+)\b(?!\.\d)'
    presents_waited_unmet = '\bpresents_waited_unmet[=:\t ]+(\d+)\b(?!\.\d)'
}
$g3Max = @{}
$g3Missing = @()
$g3CounterLines = 0
$g3BypassLogHits    = [regex]::Matches($measuredLog, '(?im)^.*(a wait on the presenting queue was not met|held submission runs anyway|forced_wait).*$').Count

# Tequila's forced_report logs a WARN when a held wait was passed,
# even when both per-frame rates round down to 0.00. INFO or a rounded
# zero does not supply any of the three required integer counters.
$waitRatePattern = '(?im)^(?<prefix>[^\r\n]*?)queues: waits a present passed unmet per frame: fence (?<fence>\d+\.\d+), memory value (?<memory>\d+\.\d+)(?=\s|$)'
$g3WaitRateWarnings = 0
foreach ($sample in [regex]::Matches($measuredLog, $waitRatePattern)) {
    if ($sample.Groups['prefix'].Value -match '\bWARN(?:ING)?\b' -or
        $sample.Groups['fence'].Value -match '[1-9]' -or
        $sample.Groups['memory'].Value -match '[1-9]') {
        $g3WaitRateWarnings++
    }
}

$pmPassSummaries = @()
$pmRatioOk = $true
$pmAppPctOk = $true
$pmHasFrames = $false
foreach ($ps in $passSpecs) {
    if (-not $ps.measured) { continue }
    $missing = @()
    foreach ($key in $g3Patterns.Keys) {
        $values = @(Get-IntMatches $passData[$ps.name].logText $g3Patterns[$key])
        if ($values.Count -eq 0) {
            $missing += $key
            continue
        }
        $g3CounterLines += $values.Count
        $peak = ($values | Measure-Object -Maximum).Maximum
        if (-not $g3Max.ContainsKey($key) -or $peak -gt $g3Max[$key]) { $g3Max[$key] = $peak }
    }
    $m = $passData[$ps.name].metrics
    if ($m -and $m.presentmon -and $m.presentmon.validFrames -ge 2) {
        $pmHasFrames = $true
        $ratio = $m.presentmon.displayToPresentRatio.median
        $appPct = $m.presentmon.applicationFramePct
        if ($null -eq $ratio) { $missing += 'displayToPresentRatio.median' }
        elseif ($ratio -lt 0.97 -or $ratio -gt 1.03) { $pmRatioOk = $false }
        if ($null -eq $appPct) { $missing += 'applicationFramePct' }
        elseif ($appPct -ne 100.0) { $pmAppPctOk = $false }
        $pmPassSummaries += [ordered]@{
            pass                = $ps.name
            validFrames         = $m.presentmon.validFrames
            applicationFramePct = $appPct
            ratioMedian         = $ratio
            presentMode         = $m.presentmon.dominantPresentMode
        }
    } else { $missing += 'PresentMon frames' }
    if ($missing.Count) {
        $g3Missing += [ordered]@{ pass = $ps.name; missing = $missing }
    }
}
$maxWaitsUnmet = $g3Max['waits_passed_unmet']
$maxForcedSub = $g3Max['forced_submissions']
$maxPresentsUnmet = $g3Max['presents_waited_unmet']

$g3Violations = @()
if ($maxWaitsUnmet -gt 0) { $g3Violations += "waits_passed_unmet=$maxWaitsUnmet" }
if ($maxForcedSub -gt 0) { $g3Violations += "forced_submissions=$maxForcedSub" }
if ($maxPresentsUnmet -gt 0) { $g3Violations += "presents_waited_unmet=$maxPresentsUnmet" }
if ($g3BypassLogHits -gt 0) { $g3Violations += "present_bypass_warnings=$g3BypassLogHits" }
if ($g3WaitRateWarnings -gt 0) { $g3Violations += "unmet_wait_rate_warnings=$g3WaitRateWarnings" }
if ($pmHasFrames -and -not $pmAppPctOk) { $g3Violations += 'applicationFramePct must be 100%' }
if ($pmHasFrames -and -not $pmRatioOk) { $g3Violations += 'median display/present ratio outside 0.97-1.03' }

$g3Status = 'PASS'
$g3Detail = ''
if ($g3Violations.Count -gt 0) {
    $g3Status = 'FAIL'
    $g3Detail = $g3Violations -join '; '
} elseif (-not $pmHasFrames) {
    $g3Status = 'HOLD'
    $g3Detail = 'no usable PresentMon ETW frames captured (needs Admin or Performance Log Users)'
} elseif ($g3Missing.Count -gt 0) {
    $g3Status = 'HOLD'
    $g3Detail = 'Missing G3 evidence. ' + (($g3Missing | ForEach-Object { "$($_.pass) needs $($_.missing -join ', ')" }) -join '; ')
} else {
    $g3Detail = "waits_passed_unmet=0, forced_submissions=0, presents_waited_unmet=0, 100% Application frames, PresentMon ratio in 0.97-1.03 ($($pmPassSummaries.Count) pass(es))"
}

$g3 = [ordered]@{
    status        = $g3Status
    detail        = $g3Detail
    missingEvidence = $g3Missing
    counterLines  = $g3CounterLines
    presentmon    = $pmPassSummaries
    counts        = [ordered]@{
        waits_passed_unmet    = $maxWaitsUnmet
        forced_submissions    = $maxForcedSub
        presents_waited_unmet = $maxPresentsUnmet
        bypass_warnings       = $g3BypassLogHits
        wait_rate_warnings    = $g3WaitRateWarnings
    }
}

# ==============================================================================
# G4: Loops & Mesh (mesh-scope DispatchMesh / ExecuteIndirect focus)
# NOTE: the indirect drop counter only matches host lines formatted as
# "dropped per frame: <n> indirect executions" (strict adjacency). The normal
# host stats line "dropped per frame: 0 without a host pipeline (..), N indirect
# executions" reports executions executed, NOT dropped, and must not trip G4.
# ==============================================================================
$g4LoopsStopped   = Get-IntMatches $combinedLog '(?:loops_stopped|loop_abort|loop_limit_hit)[=:\s]+(\d+)'
$g4LoopLimitVal   = Get-IntMatches $combinedLog '(?:loop_limit|DEFAULT_LOOP_LIMIT)[=:\s]+(\d+)'
$g4MeshYzIgnored  = Get-IntMatches $combinedLog 'mesh_yz_ignored[=:\s]+(\d+)'
$g4IndirectDrop   = Get-IntMatches $combinedLog 'indirect_dropped[=:\s]+(\d+)'
$g4IndirectFrameDrop = Get-DoubleMatches $combinedLog 'dropped per frame:\s*(\d+(?:\.\d+)?)\s+indirect executions'

$p3Text = if ($passData.Contains($meshScopeSpecName)) { $passData[$meshScopeSpecName].logText } else { '' }
$meshScopeText = if ($p3Text) { $p3Text } else { $combinedLog }
$meshScopeName = if ($p3Text) { $meshScopeSpecName } else { 'all_passes' }

$g4DispatchMesh    = Get-IntMatches $meshScopeText 'DispatchMesh(?:X)?[=:\s]+(\d+)'
$g4ExecuteIndirect = Get-IntMatches $meshScopeText 'ExecuteIndirect[=:\s]+(\d+)'
$dmSum = 0L; foreach ($x in $g4DispatchMesh) { $dmSum += $x }
$eiSum = 0L; foreach ($x in $g4ExecuteIndirect) { $eiSum += $x }

$maxLoopsStopped  = if ($g4LoopsStopped.Count) { ($g4LoopsStopped | Measure-Object -Maximum).Maximum } else { 0 }
$maxLoopLimit     = if ($g4LoopLimitVal.Count) { ($g4LoopLimitVal | Measure-Object -Maximum).Maximum } else { 0 }
$maxMeshYz        = if ($g4MeshYzIgnored.Count) { ($g4MeshYzIgnored | Measure-Object -Maximum).Maximum } else { 0 }
$maxIndDrop       = if ($g4IndirectDrop.Count) { ($g4IndirectDrop | Measure-Object -Maximum).Maximum } else { 0 }
$maxIndFrameDrop  = if ($g4IndirectFrameDrop.Count) { ($g4IndirectFrameDrop | Measure-Object -Maximum).Maximum } else { 0.0 }

$g4CounterLines = $g4LoopsStopped.Count + $g4LoopLimitVal.Count + $g4MeshYzIgnored.Count + $g4IndirectDrop.Count + $g4DispatchMesh.Count + $g4ExecuteIndirect.Count

$g4Violations = @()
if ($maxLoopsStopped -gt 0) { $g4Violations += "loops_stopped=$maxLoopsStopped" }
if ($maxLoopLimit -gt 0) { $g4Violations += "loop_limit=$maxLoopLimit (must be 0)" }
if ($maxMeshYz -gt 0) { $g4Violations += "mesh_yz_ignored=$maxMeshYz" }
if (-not ($maxIndDrop -eq 0 -and $maxIndFrameDrop -eq 0)) { $g4Violations += "indirect_dropped=$maxIndDrop (per_frame=$maxIndFrameDrop)" }

$g4Status = 'PASS'
$g4Detail = ''
if ($g4Violations.Count -gt 0) {
    $g4Status = 'FAIL'
    $g4Detail = $g4Violations -join '; '
} elseif ($g4CounterLines -eq 0 -or -not $p3Text) {
    $g4Status = 'HOLD'
    $g4Detail = if (-not $p3Text) { "$meshScopeSpecName log missing; G4 mesh/indirect check incomplete" } else { 'no G4 counter receipt emitted (loops_stopped / mesh_yz_ignored / indirect_dropped / DispatchMesh / ExecuteIndirect)' }
} elseif (($dmSum -le 0) -or ($eiSum -le 0)) {
    $g4Status = 'HOLD'
    $g4Detail = "both DispatchMesh and ExecuteIndirect must be non-zero in $meshScopeName (DispatchMesh=$dmSum, ExecuteIndirect=$eiSum)"
} else {
    $g4Detail = "loops_stopped=0, mesh_yz_ignored=0, indirect_dropped=0, DispatchMesh=$dmSum, ExecuteIndirect=$eiSum ($meshScopeName)"
}

$g4 = [ordered]@{
    status     = $g4Status
    detail     = $g4Detail
    scope      = $meshScopeName
    counts     = [ordered]@{
        loops_stopped          = $maxLoopsStopped
        loop_limit             = $maxLoopLimit
        mesh_yz_ignored        = $maxMeshYz
        indirect_dropped       = $maxIndDrop
        indirect_per_frame_max = $maxIndFrameDrop
        dispatch_mesh_sum      = $dmSum
        execute_indirect_sum   = $eiSum
        counter_lines          = $g4CounterLines
    }
}

# ==============================================================================
# Item 5: FG Counters (fg_enabled=false default; sdk_presented_frames - 1 vs PresentMon +-1)
# ==============================================================================
$fgEnabledDetected = $false
if ([regex]::IsMatch($combinedLog, '(?i)fg_enabled\s*[=:]\s*true|[A-Z0-9_]+_FRAME_GENERATION\s*=\s*(?:1|true|on)|[A-Z0-9_]+_FRAMEGEN\s*=\s*(?:1|true|on)|POST_REARM_GRACE')) {
    $fgEnabledDetected = $true
}
if ($fairJson -and $fairJson.frameGeneration -eq $true) { $fgEnabledDetected = $true }

$sdkMatches = Get-IntMatches $combinedLog 'sdk_presented_frames[=:\s]+(\d+)'
$sdkPresented = if ($sdkMatches.Count) { ($sdkMatches | Measure-Object -Maximum).Maximum } else { $null }

# Match against PresentMon total presented frames across passes (or the pass emitting sdk_presented_frames)
$pmPresentedTotal = 0
foreach ($ps in $passSpecs) {
    $m = $passData[$ps.name].metrics
    if ($m -and $m.presentmon) { $pmPresentedTotal += [int]$m.presentmon.totalRows }
}

$item5Delta = $null
$item5Status = 'PASS'
$item5Detail = ''
if ($fgEnabledDetected) {
    $item5Status = 'FAIL'
    $item5Detail = 'fg_enabled is true or FG/POST_REARM_GRACE active by default'
} elseif ($null -ne $sdkPresented) {
    if ($pmPresentedTotal -le 0) {
        $item5Status = 'HOLD'
        $item5Detail = "sdk_presented_frames=$sdkPresented emitted, but PresentMon recorded 0 presented frames"
    } else {
        $item5Delta = ($sdkPresented - 1) - $pmPresentedTotal
        if ([math]::Abs($item5Delta) -le 1) {
            $item5Status = 'PASS'
            $item5Detail = "fg_enabled=false; (sdk_presented_frames-1)=$($sdkPresented - 1) matches PresentMon=$pmPresentedTotal (delta=$item5Delta)"
        } else {
            $item5Status = 'FAIL'
            $item5Detail = "fg_enabled=false; (sdk_presented_frames-1)=$($sdkPresented - 1) diverges from PresentMon=$pmPresentedTotal (delta=$item5Delta, allowed +-1)"
        }
    }
} elseif ($fairJson -and $fairJson.PSObject.Properties['frameGeneration'] -and $fairJson.frameGeneration -eq $false) {
    # Owner-approved evidence PASS rule (2026-12-19, Option A): fg off confirmed
    # by env/log markers (fgEnabledDetected false) + fair.json frameGeneration=false.
    $item5Status = 'PASS'
    $item5Detail = 'fg_enabled=false confirmed (no FG/POST_REARM_GRACE markers; fair.json frameGeneration=false); sdk_presented_frames not emitted by this host - PASS by owner-approved evidence rule (2026-12-19)'
} else {
    $item5Status = 'HOLD'
    $item5Detail = 'fg_enabled=false by markers, but sdk_presented_frames counter was not emitted and fair.json frameGeneration=false confirmation is missing; cannot verify Item 5'
}

$item5 = [ordered]@{
    status                      = $item5Status
    detail                      = $item5Detail
    fg_enabled                  = $fgEnabledDetected
    sdk_presented_frames        = $sdkPresented
    presentmon_presented_frames = $pmPresentedTotal
    delta                       = $item5Delta
    evidence                    = [ordered]@{
        fg_enabled_detected       = $fgEnabledDetected
        sdk_presented_frames      = $sdkPresented
        presentmon_presented_frames = $pmPresentedTotal
        note                      = $(if ($item5Status -eq 'PASS' -and $null -eq $sdkPresented) { 'Owner-approved evidence PASS (2026-12-19): fg_enabled=false confirmed by env/log markers + fair.json frameGeneration=false; sdk counter not emitted by this host' } else { 'fg off confirmed; sdk counter not emitted by this host' })
    }
}

# ==============================================================================
# Overall Verdict
# ==============================================================================
$statuses = @($g1.status, $g2.status, $g3.status, $g4.status, $item5.status)
$overall = if ($statuses -contains 'FAIL') { 'REJECT' }
           elseif ($summaryJson -and $summaryJson.overallStatus -and $summaryJson.overallStatus -ne 'COMPLETED') { 'REJECT' }
           elseif ($statuses -contains 'HOLD') { 'HOLD' }
           else { 'PASS' }

function Get-DictPairs($obj) {
    $pairs = @()
    if ($null -eq $obj) { return $pairs }
    if ($obj -is [System.Collections.IDictionary]) {
        foreach ($k in $obj.Keys) { $pairs += [pscustomobject]@{ Name = [string]$k; Value = $obj[$k] } }
    } else {
        foreach ($pr in $obj.PSObject.Properties) { $pairs += [pscustomobject]@{ Name = $pr.Name; Value = $pr.Value } }
    }
    return $pairs
}

function Format-ParityFindings($fair) {
    $parts = @()
    if ($fair -and $fair.findings) {
        foreach ($f in @($fair.findings)) {
            if (-not $f) { continue }
            if ($f.PSObject.Properties['wrong']) {
                foreach ($pr in @(Get-DictPairs $f.wrong)) { $parts += ("wrong {0} ({1})" -f $pr.Name, $pr.Value) }
            }
            if ($f.PSObject.Properties['missing']) {
                foreach ($pr in @(Get-DictPairs $f.missing)) { $parts += ("missing {0} ({1})" -f $pr.Name, $pr.Value) }
            }
            if ($f.kind -eq 'shortcut_or_override') {
                $overrideText = "override {0} ({1})" -f $f.what, $f.match
                if ($f.PSObject.Properties['averagePerFrame']) { $overrideText += (" (average_per_frame={0}, readings={1})" -f $f.averagePerFrame, $f.readings) }
                $parts += $overrideText
            }
        }
    }
    if ($fair -and $fair.downscaleDetected) { $parts += 'downscaleDetected=true' }
    if ($fair -and $fair.shaderReplacementDetected) { $parts += 'shaderReplacementDetected=true' }
    return ($parts -join '; ')
}

# Schema v1 (additive): per-gate manualReviewRequired mirrors the legacy
# HOLD-on-static-audit-gates rule; parity is always emitted.
$gates = [ordered]@{
    G1    = $g1
    G2    = $g2
    G3    = $g3
    G4    = $g4
    Item5 = $item5
}
foreach ($gk in @('G1', 'G2', 'G3', 'G4', 'Item5')) {
    $gst = [string]$gates[$gk].status
    $gates[$gk]['manualReviewRequired'] = ($gst -eq 'HOLD' -and $gk -in @('G2', 'G4', 'Item5'))
}
$parity = [ordered]@{ status = 'HOLD'; detail = 'console parity not recorded (fair.json missing or has no consoleValuesHeld)' }
if ($fairJson -and $null -ne $fairJson.PSObject.Properties['consoleValuesHeld']) {
    if ([bool]$fairJson.consoleValuesHeld) {
        $parity = [ordered]@{ status = 'PASS'; detail = 'console values held' }
    } elseif (($fairJson.PSObject.Properties['parityUnverified'] -and [bool]$fairJson.parityUnverified) -or ([string]$fairJson.parityStatus -eq 'HOLD')) {
        $parity = [ordered]@{ status = 'HOLD'; detail = 'no_readback; console parity unverified from runtime' }
    } else {
        $parityDetailText = Format-ParityFindings $fairJson
        if (-not $parityDetailText) { $parityDetailText = 'consoleValuesHeld=false' }
        $parity = [ordered]@{ status = 'FAIL'; detail = "console parity mismatch; $parityDetailText" }
    }
}

$receipt = [ordered]@{
    schema        = 'activity/gate-receipt'
    schemaVersion = 1
    protocol      = $Protocol
    generatedUtc  = ([DateTime]::UtcNow.ToString('o'))
    runDir        = $RunDir
    overall       = $overall
    runStatus     = if ($summaryJson) { $summaryJson.overallStatus } else { 'UNKNOWN' }
    gates         = $gates
    parity        = $parity
}

$outParent = Split-Path -Parent $OutPath
if ($outParent) { New-Item -ItemType Directory -Force -Path $outParent | Out-Null }
$receipt | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath $OutPath -Encoding utf8
Write-Host "Gate receipt written: $OutPath (Overall: $overall | G1=$($g1.status) G2=$($g2.status) G3=$($g3.status) G4=$($g4.status) Item5=$($item5.status))"
