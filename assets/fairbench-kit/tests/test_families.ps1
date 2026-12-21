# SPDX-License-Identifier: GPL-3.0-or-later
# Standalone Windows PowerShell 5.1 / PowerShell 7 test covering the v0.11.0
# Freecam-only run_fairbench.ps1 wrapper, zero Idle CPU flags, multi-family
# CLI dry-runs (including xel.exe), GUI launcher rejection, wipeEnvPrefixes,
# and generic LEAVE_OUT / FRAME_GENERATION gate checks.
$ErrorActionPreference = 'Stop'
$KitRoot = Split-Path -Parent $PSScriptRoot
$RunnerPath = Join-Path $KitRoot 'run_fairbench.ps1'
$AuditPath = Join-Path $KitRoot 'audit_gates.ps1'
$CliPath = Join-Path $KitRoot 'activity-workbench-cli.exe'
$Work = Join-Path ([IO.Path]::GetTempPath()) ("fairbench-families-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $Work | Out-Null
$failures = New-Object System.Collections.Generic.List[string]
function Assert([bool]$Cond, [string]$Msg) {
    if ($Cond) { Write-Host "PASS: $Msg" } else { Write-Host "FAIL: $Msg" -ForegroundColor Red; $failures.Add($Msg) }
}
try {
    # 1. AST parse check & zero Idle CPU remnants in run_fairbench.ps1
    $tokens = $null; $errs = $null
    $null = [System.Management.Automation.Language.Parser]::ParseFile($RunnerPath, [ref]$tokens, [ref]$errs)
    Assert (@($errs).Count -eq 0) 'run_fairbench.ps1 parses with 0 AST errors'
    $runnerText = [IO.File]::ReadAllText($RunnerPath)
    Assert (-not ($runnerText -match 'MaxBackgroundCpuPct|MaxBackgroundGpuPct|IdlePreflight|IdleTimeoutSec|PresentMon')) 'run_fairbench.ps1 has no Idle CPU or PresentMon flags'

    # 2. Dry-run across representative families including xel.exe
    $gameExe = Join-Path $Work 'game_scarlett_master.exe'
    [IO.File]::WriteAllText($gameExe, 'game')
    $cases = @(
        @{ exe = 'tequila.exe'; family = 'tequila'; noExec = $false },
        @{ exe = 'vodka.exe'; family = 'vodka'; noExec = $false },
        @{ exe = 'jaxe.exe'; family = 'jaxe'; noExec = $false },
        @{ exe = 'vesper.exe'; family = 'vesper'; noExec = $false },
        @{ exe = 'darner.exe'; family = 'darner'; noExec = $false },
        @{ exe = 'xel.exe'; family = 'xel'; noExec = $true }
    )
    foreach ($c in $cases) {
        $portExe = Join-Path $Work $c.exe
        [IO.File]::WriteAllText($portExe, 'port')
        $raw = & $RunnerPath -ExePath $portExe -GameExe $gameExe -Profile series-s -DryRun -CliPath $CliPath
        $jsonLine = @($raw | Where-Object { "$_" -match '^\{' } | Select-Object -Last 1)
        Assert ($jsonLine.Count -eq 1) "dry-run emitted JSON for $($c.exe)"
        $plan = "$jsonLine" | ConvertFrom-Json
        Assert ($plan.dry_run -eq $true) "dry_run=true for $($c.exe)"
        Assert ($plan.runner -eq 'native-virage-dll') "runner=native-virage-dll for $($c.exe)"
        Assert ($plan.family -eq $c.family) "family($($c.exe)) = $($plan.family) (expected $($c.family))"
        if ($c.noExec) {
            Assert (-not ($plan.cli_args -contains '--execute')) "xel omits --execute"
            Assert (-not ($plan.cli_args -contains '--console')) "xel omits --console"
        } else {
            Assert (($plan.cli_args -contains '--execute') -and ($plan.cli_args -contains '--console')) "$($c.exe) includes --execute --console"
        }
        $noMods = @($plan.parity_env.PSObject.Properties.Name | Where-Object { $_ -match '_NO_MODS$' })
        Assert ($noMods.Count -eq 0) "$($c.exe) never sets *_NO_MODS"
    }

    # 3. GUI launcher rejection
    foreach ($l in @('VesperLauncher.exe', 'mandy-launcher.exe', 'xeleration.exe', 'shadder.exe', 'revive.exe')) {
        $bad = Join-Path $Work $l
        [IO.File]::WriteAllText($bad, 'gui')
        $rejected = $false
        try {
            $null = & $RunnerPath -ExePath $bad -GameExe $gameExe -Profile series-s -DryRun -CliPath $CliPath 2>&1
        } catch {
            $rejected = $true
        }
        Assert $rejected "rejects launcher $l"
    }

    # 4. wipeEnvPrefixes parity in series_s and series_x
    $ss = (Get-Content -LiteralPath (Join-Path $KitRoot 'config\series_s.json') -Raw | ConvertFrom-Json).wipeEnvPrefixes
    $sx = (Get-Content -LiteralPath (Join-Path $KitRoot 'config\series_x.json') -Raw | ConvertFrom-Json).wipeEnvPrefixes
    Assert (($ss -join ',') -eq ($sx -join ',')) 'series_s and series_x wipeEnvPrefixes identical'
    foreach ($req in @('JAXE', 'VESPER', 'LEONIDA', 'MANDY', 'SIXMOON', 'XEL', 'XCL', 'VODKA', 'KELVAROQ', 'TEQUILA', 'SHADDER', 'CNF', 'VIBOX', 'LEGEND', 'DARNER')) {
        Assert ($ss -contains $req) "wipeEnvPrefixes includes $req"
    }

    # 5. Generic LEAVE_OUT & FRAME_GENERATION patterns in audit_gates.ps1
    $gDir = Join-Path $Work 'gate-run'
    New-Item -ItemType Directory -Force -Path $gDir | Out-Null
    [IO.File]::WriteAllText((Join-Path $gDir 'fair.json'), '{"frameGeneration":false}')
    [IO.File]::WriteAllText((Join-Path $gDir 'run_summary.json'), '{"overallStatus":"COMPLETED"}')
    [IO.File]::WriteAllText((Join-Path $gDir 'runtime_pass0.log'), "JAXE_LEAVE_OUT=shadow`nVESPER_FRAME_GENERATION=1`n")
    $receipt = Join-Path $gDir 'receipt.json'
    & $AuditPath -RunDir $gDir -Protocol official -OutPath $receipt 6>$null
    $parsed = Get-Content -Raw -LiteralPath $receipt | ConvertFrom-Json
    Assert ($parsed.gates.G1.status -eq 'FAIL') "G1 fails on generic JAXE_LEAVE_OUT (got $($parsed.gates.G1.status))"
    Assert ($parsed.gates.Item5.status -eq 'FAIL') "Item5 fails on generic VESPER_FRAME_GENERATION=1 (got $($parsed.gates.Item5.status))"

    if ($failures.Count -gt 0) {
        throw "$($failures.Count) failure(s): $($failures -join '; ')"
    }
    Write-Host "ALL MULTI-FAMILY FAIRBENCH TESTS PASSED"
} finally {
    Remove-Item -LiteralPath $Work -Recurse -Force -ErrorAction SilentlyContinue
}
