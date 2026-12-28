<#
.SYNOPSIS
  FairBench-Kit v0.11.0 (Freecam-only): universal 2-pass VIrage v0.7.3 runner
  backed by the native Rust activity-workbench-cli.exe virage.dll runner.
  Zero external capture utility, zero background load gate, zero admin needed.
  Compatible with Windows PowerShell 5.1 and PowerShell 7 (ASCII only).
#>
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 ERROR890 (origin: ScikuVRC/luna-benchmark-studio); modifications Copyright (C) 2026 DatUub
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ExePath,
    [string]$GameExe = $env:FAIRBENCH_GAME_EXE,
    [ValidateSet('series-s', 'series-x')][string]$Profile = 'series-s',
    [string]$Console = '',
    [string]$BuildName = '',
    [string]$CommitId = '',
    [string]$RunCode = '',
    [ValidateRange(1, 1000)][int]$FpsCap = 240,
    [string]$Track = 'virage-reference',
    [switch]$SkipWarmup,
    [switch]$WarmCache,
    [switch]$DownloadTools,
    [switch]$DryRun,
    [string]$HomeDir = '',
    [string]$OutDir = '',
    [string]$CliPath = ''
)

$ErrorActionPreference = 'Stop'
try { Import-Module Microsoft.PowerShell.Utility -ErrorAction Stop } catch { }
$KitRoot = $PSScriptRoot

$RunCode = if ($RunCode) { "$RunCode".Trim().ToUpperInvariant() } elseif ($env:BENCH_RUN_CODE) { "$env:BENCH_RUN_CODE".Trim().ToUpperInvariant() } else { '' }
if ($RunCode) {
    if ($RunCode -in @('AV-XXXX-XXXX', 'AV-7K3Q-9M2P') -or $RunCode -notmatch '^AV-(?:[0-9A-F]{16}|[A-Z0-9]{4}-[A-Z0-9]{4})$') {
        throw "Malformed -RunCode '$RunCode': expected AV- followed by 16 hex digits or AV-XXXX-XXXX."
    }
}

$exeStem = [IO.Path]::GetFileNameWithoutExtension($ExePath).ToLowerInvariant()
$guiLaunchers = @(
    'vesperlauncher', 'vesper-launcher', 'mandy-launcher', 'mandylauncher',
    'tequila-launcher', 'xeleration', 'gimzzylarp', 'shadder', 'revive',
    'launcher', 'updater', 'setup', 'unins000'
)
if ($exeStem -in $guiLaunchers -or $exeStem -like '*-launcher' -or $exeStem -like '*_launcher' -or $exeStem -like '*launcher') {
    if ($exeStem -notin @('jaxe', 'tequila', 'vodka', 'vesper', 'mothercore', 'xel', 'xcl')) {
        throw "GUI launcher '$exeStem.exe' selected. Pick the port engine executable instead (e.g. vodka.exe, tequila.exe, vesper.exe, jaxe.exe, shadder-v11-engine.exe, xel.exe)."
    }
}

if (-not (Test-Path -LiteralPath $ExePath -PathType Leaf)) {
    throw "Port executable not found: $ExePath"
}
if (-not $GameExe -or -not (Test-Path -LiteralPath $GameExe -PathType Leaf)) {
    throw "Game executable not found: '$GameExe'. Pass -GameExe <path to game_scarlett_master.exe> or set FAIRBENCH_GAME_EXE."
}

$resolvedExe = (Resolve-Path -LiteralPath $ExePath).Path
$resolvedGame = (Resolve-Path -LiteralPath $GameExe).Path
if ($resolvedExe -ieq $resolvedGame) {
    throw "Build executable and game executable must be separate files."
}

$cliCandidates = @()
if ($CliPath) { $cliCandidates += $CliPath }
$cliCandidates += (Join-Path $KitRoot 'activity-workbench-cli.exe')
$cliCandidates += (Join-Path (Split-Path -Parent $KitRoot) 'activity-workbench-cli.exe')
$cliCandidates += (Join-Path (Join-Path (Split-Path -Parent $KitRoot) 'tools') 'activity-workbench-cli.exe')
$resolvedCli = $cliCandidates | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
if (-not $resolvedCli) {
    throw "activity-workbench-cli.exe not found beside run_fairbench.ps1. Pass -CliPath <path>."
}

$effectiveConsole = if ($Console) { $Console.Trim().ToUpperInvariant() } elseif ($Profile -eq 'series-x') { 'X' } else { 'S' }
if ($effectiveConsole -notin @('S', 'X', 'BOTH')) {
    throw "Invalid -Console '$Console': expected S, X, or BOTH."
}
$effectiveProfile = if ($effectiveConsole -eq 'X') { 'series-x' } else { 'series-s' }

$cliArgs = @(
    'flight',
    '--exe', $resolvedExe,
    '--game-exe', $resolvedGame,
    '--console', $effectiveConsole,
    '--profile', $effectiveProfile,
    '--fps-cap', "$FpsCap",
    '--track', $Track
)
if ($HomeDir) { $cliArgs += @('--home', $HomeDir) }
if ($SkipWarmup) { $cliArgs += '--skip-warmup' }
if ($WarmCache) { $cliArgs += '--warm-cache' }
if ($DownloadTools) { $cliArgs += '--download-tools' }
if ($RunCode) { $cliArgs += @('--run-code', $RunCode) }
if ($DryRun) { $cliArgs += '--dry-run' }

$prevErr = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
$stdoutLines = New-Object System.Collections.Generic.List[string]
try {
    & $resolvedCli @cliArgs 2>&1 | ForEach-Object {
        $text = "$_"
        if ($_ -is [System.Management.Automation.ErrorRecord]) {
            Write-Host $text
        } else {
            $stdoutLines.Add($text)
        }
    }
    $exitCode = $LASTEXITCODE
} finally {
    $ErrorActionPreference = $prevErr
}

if ($DryRun) {
    foreach ($line in $stdoutLines) { Write-Output $line }
    exit $exitCode
}

$jsonText = ($stdoutLines | Where-Object { $_.TrimStart().StartsWith('{') } | Select-Object -Last 1)
if (-not $jsonText) {
    foreach ($line in $stdoutLines) { Write-Host $line }
    if ($exitCode -eq 0) { $exitCode = 1 }
    throw "activity-workbench-cli flight produced no JSON result (exit $exitCode)."
}

$result = $jsonText | ConvertFrom-Json
$runs = if ($result.PSObject.Properties.Name -contains 'runs') { @($result.runs) } else { @($result) }

$targetOut = if ($OutDir) { $OutDir } else { Join-Path $KitRoot 'out' }
$targetZips = Join-Path $KitRoot 'zips'
New-Item -ItemType Directory -Force -Path $targetOut, $targetZips | Out-Null

foreach ($r in $runs) {
    $zipPath = [string]$r.bundle_zip
    if (-not $zipPath -or -not (Test-Path -LiteralPath $zipPath -PathType Leaf)) {
        Write-Warning "No bundle_zip exported for Series $($r.console) ($($r.status))."
        continue
    }
    $leaf = Split-Path -Leaf $zipPath
    $destOut = Join-Path $targetOut $leaf
    $destZip = Join-Path $targetZips $leaf
    Copy-Item -LiteralPath $zipPath -Destination $destOut -Force
    Copy-Item -LiteralPath $zipPath -Destination $destZip -Force

    $parityHeld = ($null -ne $r.audit -and $r.audit.parity_status -eq 'PASS')
    $cutsCount = if ($null -ne $r.audit -and $null -ne $r.audit.cuts_count) { [int]$r.audit.cuts_count } else { 0 }
    $publishable = ([bool]$r.complete -and $parityHeld -and ($cutsCount -eq 0))
    $sha = (Get-FileHash -LiteralPath $destOut -Algorithm SHA256).Hash.ToLowerInvariant()
    $marker = [ordered]@{
        schema       = 1
        protocol     = 'virage-freecam-2pass'
        build        = if ($BuildName) { $BuildName } else { [string]$r.build }
        commit       = $CommitId
        console      = [string]$r.console
        status       = [string]$r.status
        complete     = [bool]$r.complete
        publishable  = $publishable
        parityStatus = if ($null -ne $r.audit) { [string]$r.audit.parity_status } else { 'UNKNOWN' }
        cutsCount    = $cutsCount
        zip          = $leaf
        sha256       = $sha
        readyUtc     = [DateTime]::UtcNow.ToString('o')
    }
    $readyPath = Join-Path $targetOut (([IO.Path]::GetFileNameWithoutExtension($leaf)) + '.ready')
    ($marker | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath $readyPath -Encoding ascii
    Write-Output "FAIRBENCH_ZIP=$destOut"
}

Write-Output $jsonText
exit $exitCode
