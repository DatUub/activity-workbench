# SPDX-License-Identifier: GPL-3.0-or-later
# Standalone Windows PowerShell 5.1 test. No game, GPU, or admin rights required.
$ErrorActionPreference = 'Stop'
$parent = (Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path
$name = "fairbench-g3-$([guid]::NewGuid().ToString('N'))"
$dir = Join-Path $parent $name
$receipt = Join-Path $dir 'receipt.json'
$audit = Join-Path $PSScriptRoot '../audit_gates.ps1'
$zero = 'waits_passed_unmet=0 forced_submissions=0 presents_waited_unmet=0'
$ok = '{"presentmon":{"validFrames":99,"applicationFramePct":100,"displayToPresentRatio":{"median":1.0}}}'
function Write-Fixture([string]$file, [string]$text) {
    [IO.File]::WriteAllText((Join-Path $dir $file), $text)
}
function Test-Gate([string]$expected, [string]$why, [string]$pass='', [string]$missing='') {
    & $audit -RunDir $dir -Protocol official -OutPath $receipt 6>$null
    $g = (Get-Content -Raw -LiteralPath $receipt | ConvertFrom-Json).gates.G3
    if ($g.status -ne $expected) { throw "$why expected $expected but got $($g.status), $($g.detail)" }
    if ($pass -and -not ($g.missingEvidence | Where-Object { $_.pass -eq $pass -and $_.missing -contains $missing })) {
        throw "$why missing detail for $pass ($missing)"
    }
    Write-Host "ok - $why"
}
New-Item -ItemType Directory -Path $dir | Out-Null
try {
    Write-Fixture 'fair.json' '{"frameGeneration":false}'
    Write-Fixture 'run_summary.json' '{"overallStatus":"COMPLETED"}'
    Write-Fixture 'runtime_pass0.log' 'forced_submissions=7'
    foreach ($i in 2..4) {
        Write-Fixture "runtime_pass$i.log" $zero
        Write-Fixture "metrics_pass$i.json" $ok
    }
    Test-Gate PASS 'Warmup excluded from measured passes'
    Write-Fixture 'runtime_pass4.log' 'presents_waited=9'
    Test-Gate HOLD 'Unrelated counters cannot fill a missing pass' openworld-rtoff forced_submissions
    Write-Fixture 'runtime_pass4.log' 'unmet_waits=0 forced_submissions=0'
    Test-Gate HOLD 'Partial counters' openworld-rtoff presents_waited_unmet
    Write-Fixture 'runtime_pass2.log' "$zero forced_submissions=3"
    Test-Gate FAIL 'A known violation takes precedence over missing evidence'
    Write-Fixture 'runtime_pass2.log' $zero
    Write-Fixture 'runtime_pass4.log' ($zero -replace 'waits_passed_unmet','unmet_waits')
    Test-Gate PASS 'Counter alias accepted'
    $rates = 'queues: waits a present passed unmet per frame: fence 0.00, memory value 0.00 (0 means every held submission ran after what it waited for)'
    Write-Fixture 'runtime_pass0.log' "WARN $rates"
    Write-Fixture 'runtime_pass4.log' "INFO $rates"
    Test-Gate HOLD 'Rounded per-frame rates cannot supply counters' openworld-rtoff forced_submissions
    Write-Fixture 'runtime_pass4.log' "WARN larp_gpu::queue: $rates"
    Test-Gate FAIL 'A Tequila warning survives rounding and missing evidence'
    Write-Fixture 'runtime_pass4.log' ($rates -replace 'fence 0.00','fence 0.01')
    Test-Gate FAIL 'Nonzero unmet fence rate without level'
    Write-Fixture 'runtime_pass4.log' ("$zero`n$rates" -replace 'value 0.00','value 1.00')
    Test-Gate FAIL 'Nonzero unmet memory rate overrules zeros'
    Write-Fixture 'runtime_pass4.log' ($zero -replace 'forced_submissions=0','forced_submissions=0.01')
    Test-Gate HOLD 'Decimals cannot supply integer counter evidence' openworld-rtoff forced_submissions
    Write-Fixture 'runtime_pass4.log' "$zero`nINFO $rates"
    Test-Gate PASS 'Quiet rate report with full counters, warmup warning excluded'
    Write-Fixture 'metrics_pass3.json' '{}'
    Test-Gate HOLD 'PresentMon missing on one pass' openworld 'PresentMon frames'
    Write-Fixture 'metrics_pass3.json' '{"presentmon":{"validFrames":40,"applicationFramePct":100}}'
    Test-Gate HOLD 'Missing median' openworld 'displayToPresentRatio.median'
    Write-Fixture 'metrics_pass3.json' ($ok -replace '100','90')
    Test-Gate FAIL 'Non-application frames'
    Write-Fixture 'metrics_pass3.json' ($ok -replace '1\.0','1.04')
    Test-Gate FAIL 'Invalid display to present ratio'
    Write-Fixture 'metrics_pass3.json' $ok
    foreach ($i in 2..4) { Write-Fixture "runtime_pass$i.log" '' }
    Test-Gate HOLD 'Absent counters never imply zero' prologue waits_passed_unmet
    $counts = (Get-Content -Raw -LiteralPath $receipt | ConvertFrom-Json).gates.G3.counts
    if ($null -ne $counts.waits_passed_unmet) { throw 'Missing counter reported as a reading' }
} finally {
    $resolved = (Resolve-Path -LiteralPath $dir).Path
    if ($resolved -ne [IO.Path]::GetFullPath((Join-Path $parent $name))) { throw 'Unexpected test directory' }
    Get-ChildItem -LiteralPath $resolved -File | Remove-Item
    [IO.Directory]::Delete($resolved)
}
