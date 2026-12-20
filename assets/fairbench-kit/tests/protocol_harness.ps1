<#
.SYNOPSIS
  Gap 2 protocol harness for the fairbench kit. No game launch. Extracts the
  pure schedule, RT-low, parity, hash, and union-assembly functions from
  run_fairbench.ps1 by AST and asserts the official and fairbench schedules,
  the runtime openworld assembly, cache-wipe placement, ranking exclusion,
  RT-low parity, and protocol-aware gate scoping on synthetic run dirs.

  Cache placement is covered by source assertions plus a state-machine
  replica of the shipped wipe condition, because the wipe itself lives
  inside Invoke-PassAttempt and cannot run without a launch. The fake-run
  simulations that exercise the real runner cover the behaviour end to end.
#>
# SPDX-License-Identifier: GPL-3.0-or-later
$ErrorActionPreference = 'Continue'
$KitRoot = Split-Path -Parent $PSScriptRoot
$Work = Join-Path $env:TEMP ("fairbench-protocol-harness-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $Work | Out-Null
$failures = New-Object System.Collections.Generic.List[string]
function Assert([bool]$Cond, [string]$Msg) {
    if ($Cond) { Write-Host "PASS: $Msg" } else { Write-Host "FAIL: $Msg" -ForegroundColor Red; $failures.Add($Msg) }
}

# ---- AST: every kit script parses with 0 errors ----
$kitScripts = New-Object System.Collections.Generic.List[object]
foreach ($searchDir in @($KitRoot, (Join-Path $KitRoot 'scripts'), (Join-Path $KitRoot 'director'), (Join-Path $KitRoot 'tests'))) {
    foreach ($foundScript in @(Get-ChildItem -LiteralPath $searchDir -Filter '*.ps1' -File -ErrorAction SilentlyContinue)) {
        if (-not $kitScripts.Contains($foundScript)) { $kitScripts.Add($foundScript) }
    }
}
$kitScripts = @($kitScripts | Sort-Object FullName -Unique)
foreach ($scriptFile in $kitScripts) {
    $tokens = $null; $errs = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($scriptFile.FullName, [ref]$tokens, [ref]$errs)
    Assert (@($errs).Count -eq 0) ("AST 0 errors in " + $scriptFile.FullName.Substring($KitRoot.Length))
}

# ---- Extract shipped pure helpers ----
$runnerPath = Join-Path $KitRoot 'run_fairbench.ps1'
$runnerText = [IO.File]::ReadAllText($runnerPath)
$tokens = $null; $errs = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($runnerPath, [ref]$tokens, [ref]$errs)
$wanted = @('Get-PassSchedule', 'Get-RtLowIniMap', 'New-OpenworldUnionDir', 'Hash-DirectoryTree', 'Test-ConsoleParity', 'Get-KeyValuePairs')
$extract = New-Object System.Text.StringBuilder
foreach ($fn in $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] }, $true)) {
    if ($fn.Name -in $wanted) { [void]$extract.AppendLine($fn.Extent.Text) }
}
$extractPath = Join-Path $Work 'extracted.ps1'
$extract.ToString() | Set-Content -LiteralPath $extractPath -Encoding utf8
. $extractPath
foreach ($w in $wanted) { Assert ($null -ne (Get-Command $w -ErrorAction SilentlyContinue)) "extracted $w" }
$Inv = [Globalization.CultureInfo]::InvariantCulture

# ---- Official schedule shape ----
$official = @(Get-PassSchedule -Protocol official -KitRoot $KitRoot -PassDurationSec 90)
Assert (($official | ForEach-Object { $_.name }) -join ',' -eq 'prologue-warm,openworld-warm,prologue,openworld,openworld-rtoff') 'official names in order'
Assert (($official | ForEach-Object { $_.index }) -join ',' -eq '0,1,2,3,4') 'official indices 0-4'
Assert (($official | ForEach-Object { $_.durationSec }) -join ',' -eq '180,180,300,300,300') 'official durations 180/180/300/300/300'
Assert (($official | ForEach-Object { $_.shotEverySec }) -join ',' -eq '60,60,10,10,30') 'official shot intervals 60/60/10/10/30'
Assert (($official | ForEach-Object { $_.measured }) -join ',' -eq 'False,False,True,True,True') 'official measured flags F/F/T/T/T'
Assert ($official[4].rtMode -eq 'low' -and @($official[0..3] | Where-Object { $_.rtMode -eq 'low' }).Count -eq 0) 'official rtMode low only on openworld-rtoff'
Assert ((Split-Path -Leaf $official[0].dir) -eq 'pass0_prologue' -and (Split-Path -Leaf $official[2].dir) -eq 'pass0_prologue') 'official prologue passes use pass0 save'
Assert (@($official[1, 3, 4] | Where-Object { (Split-Path -Leaf $_.dir) -eq 'openworld' }).Count -eq 3) 'official openworld passes use openworld save'
Assert (@($official | Where-Object { $_.timelineFile }).Count -eq 0) 'official timelineFile empty for all passes'
Assert (($official | ForEach-Object { $_.inputMode }) -join ',' -eq 'prologue,openworld,prologue,openworld,openworld') 'official inputModes prologue/openworld'
Assert ($official[1].saveSource -match 'pass1_save1' -and $official[1].saveSource -match 'pass2_save2') 'official openworld saveSource records runtime union provenance'

# ---- Fairbench schedule shape (legacy behaviour, both durations) ----
foreach ($dur in @(90, 7)) {
    $fairbench = @(Get-PassSchedule -Protocol fairbench -KitRoot $KitRoot -PassDurationSec $dur)
    Assert (($fairbench | ForEach-Object { $_.name }) -join ',' -eq 'pass0_prologue,pass1_save1,pass2_save2,pass3_city') "fairbench names unchanged (duration $dur)"
    Assert (@($fairbench | Where-Object { $_.durationSec -ne $dur }).Count -eq 0) "fairbench durations all $dur"
    Assert (@($fairbench | Where-Object { -not $_.measured }).Count -eq 0) "fairbench all measured (duration $dur)"
    Assert (($fairbench | ForEach-Object { $_.timelineFile }) -join ',' -eq 'pass0_prologue_spline.json,pass1_save1_spline.json,pass2_save2_spline.json,pass3_city_spline.json') "fairbench timeline files (duration $dur)"
    Assert (($fairbench | ForEach-Object { $_.inputMode }) -join ',' -eq 'prologue_legacy,cycle,cycle,city') "fairbench inputModes (duration $dur)"
    Assert (@($fairbench | Where-Object { $_.rtMode -ne 'console' }).Count -eq 0) "fairbench all console RT (duration $dur)"
}
$unknownThrew = $false
try { $null = Get-PassSchedule -Protocol bogus -KitRoot $KitRoot } catch { $unknownThrew = $true }
Assert $unknownThrew 'unknown protocol throws in Get-PassSchedule'

# ---- Runtime openworld union assembly ----
$pass1Before = (Hash-DirectoryTree (Join-Path $KitRoot 'saves\pass1_save1')).treeSha256
$pass2Before = (Hash-DirectoryTree (Join-Path $KitRoot 'saves\pass2_save2')).treeSha256
$destDir = Join-Path $Work 'assembled_openworld'
$assembly = New-OpenworldUnionDir $KitRoot $destDir
Assert ($assembly.fileCount -eq 13) "assembled openworld has 13 files (got $($assembly.fileCount))"
$assembledFiles = @(Get-ChildItem -LiteralPath $destDir -Recurse -File | ForEach-Object { $_.FullName.Substring($destDir.Length).TrimStart('\') } | Sort-Object)
$expectedRel = @(
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\Player~333dc56ddffd8ea0\v30\0',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\Player~333dc56ddffd8ea0\v30\1',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\Player~333dc56ddffd8ea0\v30\manifest',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SARC0000~f3a9b4e1a0576c96\v1\0',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SARC0000~f3a9b4e1a0576c96\v1\1',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SARC0000~f3a9b4e1a0576c96\v1\manifest',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SARC0015~f3ad35e1a05a7da0\v49\0',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SARC0015~f3ad35e1a05a7da0\v49\1',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SARC0015~f3ad35e1a05a7da0\v49\manifest',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SettingsProfileSettings~0b4e25fca06268d0\v2\0',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SettingsProfileSettings~0b4e25fca06268d0\v2\1',
    '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SettingsProfileSettings~0b4e25fca06268d0\v2\manifest',
    '7952987A\storage\settings\settings.xml'
) | Sort-Object
Assert (($assembledFiles -join '|') -eq ($expectedRel -join '|')) 'assembled openworld file list is exactly the 13-file union'
function File-HashOf([string]$path) { (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash }
$relSarc0000 = '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SARC0000~f3a9b4e1a0576c96\v1\0'
$relSarc0015 = '7952987A\saves\0009000000000001\00000000-0000-0000-0000-00007952987a\SARC0015~f3ad35e1a05a7da0\v49\0'
Assert ((File-HashOf (Join-Path $destDir $relSarc0000)) -eq (File-HashOf (Join-Path (Join-Path $KitRoot 'saves\pass1_save1') $relSarc0000))) 'assembled SARC0000 blob matches pass1 source'
Assert ((File-HashOf (Join-Path $destDir $relSarc0015)) -eq (File-HashOf (Join-Path (Join-Path $KitRoot 'saves\pass2_save2') $relSarc0015))) 'assembled SARC0015 blob matches pass2 source'
Assert ((Hash-DirectoryTree (Join-Path $KitRoot 'saves\pass1_save1')).treeSha256 -eq $pass1Before) 'pass1_save1 tree unchanged by assembly'
Assert ((Hash-DirectoryTree (Join-Path $KitRoot 'saves\pass2_save2')).treeSha256 -eq $pass2Before) 'pass2_save2 tree unchanged by assembly'

# ---- Cache wipe placement: source assertions + state-machine replica ----
Assert (($runnerText -split 'CacheWipePending = \$true').Count -eq 2) 'cacheWipePending set true exactly once in source'
Assert (-not $runnerText.Contains('$passIdx -eq 0 -and $passAttempt -eq 1')) 'no legacy pass0-only wipe condition remains'
Assert ($runnerText.Contains('ColdWipeEligible ([bool]($script:CacheWipePending -and $passAttempt -eq 1))')) 'main attempt wipe eligibility uses cacheWipePending'
Assert ($runnerText.Contains("-ColdWipeEligible `$false")) 'probe attempts never wipe'
$simPending = $true; $simWipes = @()
$simSequence = @(
    @{ idx = 0; attempt = 1; probe = $false },
    @{ idx = 1; attempt = 1; probe = $false },
    @{ idx = 2; attempt = 1; probe = $false },
    @{ idx = 2; attempt = 2; probe = $false },
    @{ idx = 2; attempt = 0; probe = $true },
    @{ idx = 3; attempt = 1; probe = $false },
    @{ idx = 4; attempt = 1; probe = $false }
)
foreach ($step in $simSequence) {
    $eligible = (-not $step.probe) -and $simPending -and ($step.attempt -eq 1)
    if ($eligible) { $simPending = $false; $simWipes += $step.idx }
}
Assert ($simWipes.Count -eq 1 -and $simWipes[0] -eq 0) 'wipe replica fires exactly once, before first pass attempt 1'

# ---- Ranking exclusion replica (results-screen totals logic) ----
$syntheticMetrics = @(
    [pscustomobject]@{ pass = 'prologue-warm'; measured = $false; avgFps = 999.0; timeSec = 180.0 },
    [pscustomobject]@{ pass = 'openworld-warm'; measured = $false; avgFps = 888.0; timeSec = 180.0 },
    [pscustomobject]@{ pass = 'prologue'; measured = $true; avgFps = 60.0; timeSec = 300.0 },
    [pscustomobject]@{ pass = 'openworld'; measured = $true; avgFps = 50.0; timeSec = 300.0 },
    [pscustomobject]@{ pass = 'openworld-rtoff'; measured = $true; avgFps = 40.0; timeSec = 300.0 }
)
$rankedReplica = @($syntheticMetrics | Where-Object { $_.measured })
$repWeighted = 0.0; $repTime = 0.0
foreach ($m in $rankedReplica) { $repTime += $m.timeSec; $repWeighted += $m.avgFps * $m.timeSec }
Assert ([math]::Abs(($repWeighted / $repTime) - 50.0) -lt 0.001) 'ranking replica headline uses measured passes only'
Assert (($rankedReplica | ForEach-Object { $_.pass }) -join ',' -eq 'prologue,openworld,openworld-rtoff') 'ranking replica breakdown lists measured passes only'
Assert ($runnerText.Contains('$rankedMetrics = @($metrics | Where-Object { $_.measured })')) 'results screen filters ranked metrics by measured flag'

# ---- RT-low parity ----
$script:AllCuts = @([pscustomobject]@{ pattern = 'ZZZNEVERMATCHZZZ'; what = 'none' })
$cfg = Get-Content -LiteralPath (Join-Path $KitRoot 'config\series_x.json') -Raw | ConvertFrom-Json
function Readback-Line($expectObj, [hashtable]$overrides) {
    $parts = @()
    foreach ($prop in $expectObj.PSObject.Properties) {
        $val = [string]$prop.Value
        if ($overrides -and $overrides.ContainsKey($prop.Name)) { $val = [string]$overrides[$prop.Name] }
        $parts += "$($prop.Name)=$val"
    }
    return "readback #1: $($parts -join ' ')"
}
$rtLowMap = Get-RtLowIniMap
Assert ($rtLowMap['bvh_quality'] -eq 'low' -and $rtLowMap['rt_dynamic_shadows'] -eq 'off' -and $rtLowMap.Count -eq 5) 'RT-low map holds the five lowest keys'
$consoleLine = Readback-Line $cfg.expect @{}
$lowLine = Readback-Line $cfg.expect $rtLowMap
Assert ((Test-ConsoleParity $consoleLine).held) 'console readback passes without -RtLow (series-x)'
Assert (-not (Test-ConsoleParity $consoleLine -RtLow).held) 'console readback fails with -RtLow (series-x bvh high)'
Assert ((Test-ConsoleParity $lowLine -RtLow).held) 'RT-low readback passes with -RtLow'
Assert (-not (Test-ConsoleParity $lowLine).held) 'RT-low readback fails without -RtLow (series-x)'

# ---- Protocol guards in the runner source ----
Assert ($runnerText.Contains("ContainsKey('PassDurationSec')")) 'official PassDurationSec guard present'
Assert ($runnerText.Contains("ContainsKey('Passes')")) 'official default-passes resolution present'
Assert ($runnerText.Contains('New-OpenworldUnionDir $KitRoot $assembledOpenworldDir')) 'runner assembles openworld union at runtime'
Assert (-not (Test-Path -LiteralPath (Join-Path $KitRoot 'saves\openworld'))) 'no committed merged openworld save directory'

# ---- Required-pass completion replica ----
function All-Scheduled-Completed($requiredNames, $completedNames) {
    foreach ($rn in $requiredNames) { if ($rn -notin $completedNames) { return $false } }
    return $true
}
$officialNames = @($official | ForEach-Object { $_.name })
Assert (-not (All-Scheduled-Completed $officialNames @('prologue'))) 'subset completion is incomplete under official required set'
Assert (All-Scheduled-Completed $officialNames $officialNames) 'full schedule completion passes required set'

# ---- Gate scoping on a synthetic official run dir ----
function New-SyntheticRunDir([string]$Name, [string]$ColdCountersPass, [string]$FirstPassValue) {
    $dir = Join-Path $Work $Name
    New-Item -ItemType Directory -Force (Join-Path $dir 'logs') | Out-Null
    $manifestObj = [ordered]@{
        protocol = 'official'
        passSchedule = @($official | ForEach-Object { [ordered]@{ index = $_.index; name = $_.name; durationSec = $_.durationSec; shotEverySec = $_.shotEverySec; measured = $_.measured; rtMode = $_.rtMode; inputMode = $_.inputMode } })
    }
    ($manifestObj | ConvertTo-Json -Depth 6) | Set-Content -LiteralPath (Join-Path $dir 'manifest.json') -Encoding utf8
    $fairObj = [ordered]@{
        protocol = 'official'
        consoleValuesHeld = $true
        parityUnverified = $false
        frameGeneration = $false
        cacheClean = [ordered]@{ firstPass = $FirstPassValue; coldWipeBeforeWarmup = ($FirstPassValue -eq 'prologue-warm'); clearedPaths = @('cache') }
    }
    ($fairObj | ConvertTo-Json -Depth 6) | Set-Content -LiteralPath (Join-Path $dir 'fair.json') -Encoding utf8
    $summaryObj = [ordered]@{ overallStatus = 'COMPLETED'; protocol = 'official' }
    ($summaryObj | ConvertTo-Json -Depth 6) | Set-Content -LiteralPath (Join-Path $dir 'run_summary.json') -Encoding utf8
    $counterLine = '5 pipelines being made dropped=0 not_ready_skips=0 draws_and_dispatches_not_run=0 dropped per frame: 0 without a host pipeline'
    foreach ($sm in $official) {
        $logBody = if ($sm.name -eq $ColdCountersPass) { $counterLine } else { 'synthetic log line' }
        ($logBody + "`n") | Set-Content -LiteralPath (Join-Path $dir ("logs\runtime_pass$($sm.index).log")) -Encoding ascii
        $metricsObj = [ordered]@{ presentmon = [ordered]@{ validFrames = 0; totalRows = 0 } }
        ($metricsObj | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath (Join-Path $dir ("metrics_pass$($sm.index).json")) -Encoding utf8
    }
    return $dir
}
function Invoke-Audit([string]$runDirPath) {
    $receiptPath = Join-Path $runDirPath 'gate_receipt.json'
    & (Join-Path $KitRoot 'audit_gates.ps1') -RunDir $runDirPath -OutPath $receiptPath | Out-Null
    return (Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json)
}
$synCold = New-SyntheticRunDir 'synthetic-cold-in-warmup' 'prologue-warm' 'prologue-warm'
$receiptCold = Invoke-Audit $synCold
Assert ($receiptCold.protocol -eq 'official') 'synthetic official receipt stamps protocol'
Assert ($receiptCold.gates.G1.status -eq 'PASS') "synthetic G1 PASS from prologue-warm counters (got $($receiptCold.gates.G1.status): $($receiptCold.gates.G1.detail))"
Assert ($receiptCold.gates.G1.coldScope -eq 'prologue-warm') 'synthetic G1 cold scope is prologue-warm'
$synWarmOnly = New-SyntheticRunDir 'synthetic-counters-in-measured' 'prologue' 'prologue-warm'
$receiptWarmOnly = Invoke-Audit $synWarmOnly
Assert ($receiptWarmOnly.gates.G1.status -ne 'PASS') "synthetic G1 does not PASS when counters sit only in prologue (got $($receiptWarmOnly.gates.G1.status))"
$synSubset = New-SyntheticRunDir 'synthetic-subset-warm-wipe' 'prologue-warm' 'prologue'
$receiptSubset = Invoke-Audit $synSubset
Assert ($receiptSubset.gates.G1.status -eq 'HOLD' -and $receiptSubset.gates.G1.detail -match 'not applicable') "synthetic G1 HOLD when wipe preceded a later pass (got $($receiptSubset.gates.G1.status): $($receiptSubset.gates.G1.detail))"

# ---- Legacy fairbench auto-detect (no protocol stamps anywhere) ----
$legacyDir = Join-Path $Work 'synthetic-legacy'
New-Item -ItemType Directory -Force (Join-Path $legacyDir 'logs') | Out-Null
# The recorded clancy run carries skipped=true (it ran with
# -SkipColdCacheWipe) and its G1 PASS is the regression anchor. Fairbench
# audit behaviour stays legacy, so the skipped flag must not block PASS.
$legacyFair = [ordered]@{
    consoleValuesHeld = $true
    frameGeneration = $false
    cacheClean = [ordered]@{ clearedPaths = @(); skippedLockedCount = 0; skipped = $true }
}
($legacyFair | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath (Join-Path $legacyDir 'fair.json') -Encoding utf8
$legacyCounter = '5 pipelines being made dropped=0 not_ready_skips=0 draws_and_dispatches_not_run=0 dropped per frame: 0 without a host pipeline'
foreach ($idx in 0..3) {
    $body = if ($idx -eq 0) { $legacyCounter } else { 'synthetic log line' }
    ($body + "`n") | Set-Content -LiteralPath (Join-Path $legacyDir ("logs\runtime_pass$idx.log")) -Encoding ascii
}
$receiptLegacy = Invoke-Audit $legacyDir
Assert ($receiptLegacy.protocol -eq 'fairbench') 'unstamped legacy run dir auto-detects fairbench'
Assert ($receiptLegacy.gates.G1.coldScope -eq 'pass0_prologue') 'legacy G1 cold scope is pass0_prologue'
Assert ($receiptLegacy.gates.G1.status -eq 'PASS') "legacy G1 PASS from pass0 counters (got $($receiptLegacy.gates.G1.status))"

Write-Host ''
if ($failures.Count) { Write-Host "PROTOCOL HARNESS FAILURES: $($failures.Count)"; $failures | ForEach-Object { Write-Host " - $_" }; exit 1 }
Write-Host 'ALL PROTOCOL HARNESS TESTS PASSED'
