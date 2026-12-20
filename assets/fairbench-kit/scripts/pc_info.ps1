<#
.SYNOPSIS
  FairBench kit pc-info collector (Gap 4, official pc-info.json shape).

.DESCRIPTION
  CIM-primary collector ported from the official kit's pc_info.ps1 field list.
  Unknown values are $null (never invented): cores/threads/ramSpeedMhz stay
  null when CIM has no answer. No username, hostname, serial, IP or MAC keys
  are ever emitted.

  Invoke with -OutPath to write pc-info.json (the runner writes it into the
  run directory once, right after manifest.json, when a run code is supplied),
  or with no arguments to print the collected object as JSON.
#>
# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param(
    [string]$OutPath = '',
    # Explicit PresentMon path (the runner already resolved $pmPath). When
    # empty the kit tools folder next to this script is probed.
    [string]$PresentMonPath = ''
)

$ErrorActionPreference = 'Continue'

function Get-FairBenchPcInfo([string]$PmPath = '') {
    $cpu = $null; $cores = $null; $threads = $null
    try {
        $proc = Get-CimInstance Win32_Processor -ErrorAction Stop | Select-Object -First 1
        if ($proc) {
            if ($proc.Name) { $cpu = ("$($proc.Name)").Trim() }
            if ($null -ne $proc.NumberOfCores) { $cores = [int]$proc.NumberOfCores }
            if ($null -ne $proc.NumberOfLogicalProcessors) { $threads = [int]$proc.NumberOfLogicalProcessors }
        }
    } catch { }

    $gpus = @()
    try {
        $gpus = @(Get-CimInstance Win32_VideoController -ErrorAction Stop |
            Where-Object { $_.Name -and $_.Name -notmatch 'Basic|Virtual|Remote' } |
            ForEach-Object { [ordered]@{ name = "$($_.Name)"; driver = "$($_.DriverVersion)" } })
    } catch { $gpus = @() }

    $nvidiaSmi = $null
    try {
        $smiOut = & nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader 2>$null
        if ($LASTEXITCODE -eq 0 -and $smiOut) { $nvidiaSmi = (($smiOut | ForEach-Object { "$_".Trim() }) -join "`n") }
    } catch { $nvidiaSmi = $null }

    $ramGb = $null
    try {
        $cs = Get-CimInstance Win32_ComputerSystem -ErrorAction Stop
        if ($cs -and $null -ne $cs.TotalPhysicalMemory) { $ramGb = [math]::Round(([double]$cs.TotalPhysicalMemory) / 1GB, 1) }
    } catch { }

    $ramSpeedMhz = $null
    try {
        $speeds = @(Get-CimInstance Win32_PhysicalMemory -ErrorAction Stop |
            Where-Object { $null -ne $_.Speed } | ForEach-Object { [int]$_.Speed })
        if ($speeds.Count -gt 0) { $ramSpeedMhz = [int](($speeds | Measure-Object -Maximum).Maximum) }
    } catch { }

    $windows = $null
    try {
        $os = Get-CimInstance Win32_OperatingSystem -ErrorAction Stop | Select-Object -First 1
        if ($os) { $windows = "$(("$($os.Caption) $($os.Version)").Trim())" }
    } catch { }

    $laptop = $false
    try { $laptop = [bool](Get-CimInstance Win32_Battery -ErrorAction Stop | Select-Object -First 1) } catch { $laptop = $false }

    $presentMon = $false
    if ($PmPath) { $presentMon = [bool](Test-Path -LiteralPath $PmPath -PathType Leaf) }

    return [ordered]@{
        cpu         = $cpu
        cores       = $cores
        threads     = $threads
        gpus        = @($gpus)
        nvidiaSmi   = $nvidiaSmi
        ramGb       = $ramGb
        ramSpeedMhz = $ramSpeedMhz
        windows     = $windows
        laptop      = $laptop
        presentMon  = $presentMon
        kitDate     = '2026-12-19'
    }
}

# Resolve PresentMon when the caller did not supply a path: kit tools folder
# (scripts\..\tools\PresentMon.exe), mirroring the runner's $pmPath.
$resolvedPmPath = $PresentMonPath
if (-not $resolvedPmPath) {
    $kitToolsPm = Join-Path (Split-Path -Parent $PSScriptRoot) 'tools\PresentMon.exe'
    if (Test-Path -LiteralPath $kitToolsPm -PathType Leaf) { $resolvedPmPath = $kitToolsPm }
}

$pcInfo = Get-FairBenchPcInfo -PmPath $resolvedPmPath

if ($OutPath) {
    $parent = Split-Path -Parent $OutPath
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    ($pcInfo | ConvertTo-Json -Depth 5) | Set-Content -LiteralPath $OutPath -Encoding utf8
}

# Always emit the collected object so callers can capture it directly.
$pcInfo
