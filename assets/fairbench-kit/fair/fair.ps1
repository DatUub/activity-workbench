# SPDX-License-Identifier: GPL-3.0-or-later
# Fair test helpers shared by run_fairbench.ps1. This file defines functions only and
# must not execute work at dot-source time beyond those definitions, because later
# lanes append their own helpers here.
#
# Gap 3 contribution: the black-picture verdict. A shot is dark when the mean of
# (R+G+B)/3 over the central 10 to 90 percent box sampled every 17 pixels is below 20.
# Working daytime builds never go under about 35, so 20 is the margin below normal.
# The verdict is a strict majority: dark shots times two must exceed the shot count.
# Zero readable shots is never a black verdict. Unreadable files are skipped from
# both counters and logged, so one corrupt PNG cannot throw out of the check.

function Get-FairBlackStats {
    param([string]$Dir)
    Add-Type -AssemblyName System.Drawing
    $shots = @(Get-ChildItem -LiteralPath $Dir -Filter *.png -ErrorAction SilentlyContinue)
    $dark = 0
    $count = 0
    $skipped = 0
    $means = New-Object System.Collections.Generic.List[double]
    foreach ($f in $shots) {
        $bmp = $null
        try {
            $bmp = [Drawing.Bitmap]::FromFile($f.FullName)
            $s = 0.0
            $n = 0
            for ($y = [int]($bmp.Height * 0.1); $y -lt $bmp.Height * 0.9; $y += 17) {
                for ($x = [int]($bmp.Width * 0.1); $x -lt $bmp.Width * 0.9; $x += 17) {
                    $c = $bmp.GetPixel($x, $y)
                    $s += ($c.R + $c.G + $c.B) / 3.0
                    $n++
                }
            }
            $mean = if ($n) { [math]::Round($s / $n, 3) } else { 0.0 }
            [void]$means.Add([double]$mean)
            $count++
            if ($n -and ($s / $n) -lt 20) { $dark++ }
        } catch {
            $skipped++
            Write-Host "  black check: unreadable shot skipped: $($f.Name) ($($_.Exception.Message))"
        } finally {
            if ($bmp) { $bmp.Dispose() }
        }
    }
    $black = ($count -ge 1 -and ($dark * 2 -gt $count))
    return [pscustomobject]@{
        shots   = [int]$count
        dark    = [int]$dark
        skipped = [int]$skipped
        black   = [bool]$black
        means   = @($means.ToArray())
    }
}

function Test-FairBlack {
    param([string]$Dir)
    # Escape hatch kept by name for compatibility with kit 4 builds whose window the
    # screenshots cannot see. Shots are still kept and checked by eye.
    if ($env:BENCH_BLACK_CHECK_OFF -eq '1') {
        Write-Host "  black check off for this build (BENCH_BLACK_CHECK_OFF=1; screenshots kept and checked by eye)"
        return $false
    }
    $stats = Get-FairBlackStats $Dir
    return [bool]$stats.black
}
