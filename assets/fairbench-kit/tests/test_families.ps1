# SPDX-License-Identifier: GPL-3.0-or-later
# Standalone Windows PowerShell 5.1 test covering universal GTA 6 port family
# detection, multi-prefix resolution, GUI launcher rejection, XEL launch args,
# wipeEnvPrefixes, and generic LEAVE_OUT / FRAME_GENERATION gate checks.
$ErrorActionPreference = 'Stop'
$KitRoot = Split-Path -Parent $PSScriptRoot
$RunnerPath = Join-Path $KitRoot 'run_fairbench.ps1'
$AuditPath = Join-Path $KitRoot 'audit_gates.ps1'
$Work = Join-Path ([IO.Path]::GetTempPath()) ("fairbench-families-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $Work | Out-Null
$failures = New-Object System.Collections.Generic.List[string]
function Assert([bool]$Cond, [string]$Msg) {
    if ($Cond) { Write-Host "PASS: $Msg" } else { Write-Host "FAIL: $Msg" -ForegroundColor Red; $failures.Add($Msg) }
}
try {
    $tokens = $null; $errs = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($RunnerPath, [ref]$tokens, [ref]$errs)
    Assert (@($errs).Count -eq 0) 'run_fairbench.ps1 parses with 0 AST errors'

    $wanted = @('Get-DetectedFamily', 'Get-DetectedPrefix', 'Get-DetectedPrefixes', 'Test-IsGuiLauncherExe', 'Get-PortLaunchArgs', 'ConvertTo-StringList', 'Normalize-PrefixList', 'Get-OptionalProperty')
    $sb = New-Object System.Text.StringBuilder
    foreach ($fn in $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] }, $true)) {
        if ($fn.Name -in $wanted) { [void]$sb.AppendLine($fn.Extent.Text) }
    }
    $ext = Join-Path $Work 'helpers.ps1'
    $sb.ToString() | Set-Content -LiteralPath $ext -Encoding utf8
    . $ext

    # Family detection
    $famCases = @{
        'tequila.exe' = 'tequila'
        'mothercore.exe' = 'larp'
        'vodka.exe' = 'vodka'
        'jaxe.exe' = 'jaxe'
        'vesper.exe' = 'vesper'
        'leonida.exe' = 'mandy'
        'mandy.exe' = 'mandy'
        'sixmoon-amd.exe' = 'sixmoon'
        'xel.exe' = 'xel'
        'xcl.exe' = 'xcl'
        'oceandrive.exe' = 'victory'
        'vertex.exe' = 'victory'
        'darner.exe' = 'victory'
        'vividia.exe' = 'victory'
        'revive.exe' = 'victory'
        'kelvaroq-engine.exe' = 'kelvaroq'
        'clancy-larp.exe' = 'larp'
        'dagorhir.exe' = 'larp'
        'funk-larp.exe' = 'larp'
        'shadder.exe' = 'shadder'
        'kaixabank.exe' = 'larp'
        'cnf.exe' = 'cnf'
        'vibox.exe' = 'vibox'
        'legend.exe' = 'legend'
        'xeleration.exe' = 'larp'
    }
    foreach ($k in $famCases.Keys) {
        $got = Get-DetectedFamily (Join-Path $Work $k)
        Assert ($got -eq $famCases[$k]) "family($k) = $got (expected $($famCases[$k]))"
    }

    # Prefix resolution (preserving single-prefix expectations for tequila/mothercore/victory/larp)
    Assert ((@(Get-DetectedPrefixes 'C:\x\tequila.exe' 'tequila') -join ',') -eq 'LARP') 'tequila prefix stays LARP'
    Assert ((@(Get-DetectedPrefixes 'C:\x\mothercore.exe' 'larp') -join ',') -eq 'MOTHERCORE') 'mothercore prefix stays MOTHERCORE'
    Assert ((@(Get-DetectedPrefixes 'C:\x\victory.exe' 'victory') -join ',') -eq 'VICTORY') 'victory prefix stays VICTORY'
    Assert ((@(Get-DetectedPrefixes 'C:\x\jaxe.exe' 'jaxe') -join ',') -eq 'JAXE,LARP') 'jaxe prefixes JAXE,LARP'
    Assert ((@(Get-DetectedPrefixes 'C:\x\vesper.exe' 'vesper') -join ',') -eq 'VESPER,LARP') 'vesper prefixes VESPER,LARP'
    Assert ((@(Get-DetectedPrefixes 'C:\x\leonida.exe' 'mandy') -join ',') -eq 'LEONIDA,MANDY,LARP') 'mandy prefixes LEONIDA,MANDY,LARP'
    Assert ((@(Get-DetectedPrefixes 'C:\x\xel.exe' 'xel') -join ',') -eq 'XEL,XCL') 'xel prefixes XEL,XCL'
    Assert ((@(Get-DetectedPrefixes 'C:\x\vodka.exe' 'vodka') -join ',') -eq 'VODKA,LARP') 'vodka prefixes VODKA,LARP'
    Assert ((@(Get-DetectedPrefixes 'C:\x\kelvaroq-engine.exe' 'kelvaroq') -join ',') -eq 'KELVAROQ,VICTORY') 'kelvaroq prefixes KELVAROQ,VICTORY'

    # GUI launchers
    foreach ($l in @('VesperLauncher.exe', 'mandy-launcher.exe', 'xeleration.exe', 'GimzzyLarp.exe', 'tequila-launcher.exe')) {
        Assert (Test-IsGuiLauncherExe $l) "rejects launcher $l"
    }
    foreach ($r in @('vesper.exe', 'jaxe.exe', 'tequila.exe', 'xel.exe', 'leonida.exe')) {
        Assert (-not (Test-IsGuiLauncherExe $r)) "allows runtime $r"
    }

    # XEL vs standard launch args
    $xelArgs = @(Get-PortLaunchArgs 'xel' 'D:\g\game.exe' 'series-s' @() @('-skip'))
    Assert (($xelArgs -notcontains '--execute') -and ($xelArgs -notcontains '--console') -and ($xelArgs -contains '--') -and ($xelArgs -contains '-skip')) "XEL launch args omit --execute/--console: $($xelArgs -join ' ')"
    $stdArgs = @(Get-PortLaunchArgs 'jaxe' 'D:\g\game.exe' 'series-s' @() @())
    Assert (($stdArgs -contains '--execute') -and ($stdArgs -contains '--console') -and ($stdArgs -contains 'series-s')) "standard launch args keep --execute --console: $($stdArgs -join ' ')"

    # wipeEnvPrefixes parity in series_s and series_x
    $ss = (Get-Content -LiteralPath (Join-Path $KitRoot 'config\series_s.json') -Raw | ConvertFrom-Json).wipeEnvPrefixes
    $sx = (Get-Content -LiteralPath (Join-Path $KitRoot 'config\series_x.json') -Raw | ConvertFrom-Json).wipeEnvPrefixes
    Assert (($ss -join ',') -eq ($sx -join ',')) 'series_s and series_x wipeEnvPrefixes identical'
    foreach ($req in @('JAXE', 'VESPER', 'LEONIDA', 'MANDY', 'SIXMOON', 'XEL', 'XCL', 'VODKA', 'KELVAROQ', 'TEQUILA', 'SHADDER', 'CNF', 'VIBOX', 'LEGEND')) {
        Assert ($ss -contains $req) "wipeEnvPrefixes includes $req"
    }

    # Generic LEAVE_OUT & FRAME_GENERATION patterns in audit_gates.ps1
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
