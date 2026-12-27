# ab_loop.ps1: autotest.ps1 series in a loop, two DLLs in turn (A B B A A B ...), until -Hours are over.
# Waits until nobody has used the mouse or keyboard for -IdleSeconds before the first series. Stops when a file named
# STOP is in -Dir (checked between series), when a game it did not start is running, or after 3 failed series in a row.
# Always at the end: closes its own game, puts the live settings and the -Keep DLL back (compared byte for byte).
# Series are listed in -Dir\runs.csv (dll, battles asked, start, end, status, log).
param([Parameter(Mandatory)][string]$Dir, [string]$A = "45", [string]$B = "44", [string]$Keep = "45",
    [int]$Battles = 20, [double]$Hours = 4.6, [int]$IdleSeconds = 60, [int]$TitleWaitSeconds = 35)
$ErrorActionPreference = "Stop"
$Game = "E:\SteamLibrary\steamapps\common\HighFleet"
$Mod = Join-Path $Game "Modloader\mods\hf_elite_pilots.dll"
$Cfg = Join-Path $Game "Modloader\config\elite_pilots.json"
$Back = Join-Path $Dir "elite_pilots_live_backup.json"
$End = (Get-Date).AddHours($Hours)
$script:Ours = @{}
function Log([string]$m) { Write-Host ("{0:HH:mm:ss} LOOP {1}" -f (Get-Date), $m) }
Add-Type 'using System;using System.Runtime.InteropServices;public static class Idle{[StructLayout(LayoutKind.Sequential)]public struct L{public uint c;public uint t;}[DllImport("user32.dll")]static extern bool GetLastInputInfo(ref L l);public static uint S(){var l=new L();l.c=8;GetLastInputInfo(ref l);return unchecked((uint)Environment.TickCount-l.t)/1000;}}'
function Games { @(Get-Process Highfleet -ErrorAction SilentlyContinue) }
function Foreign { @(Games | Where-Object { -not $script:Ours.ContainsKey($_.Id) }) }
function Close-Ours {
    $p = @(Games | Where-Object { $script:Ours.ContainsKey($_.Id) })
    if ($p.Count) {
        $p | ForEach-Object { $_.CloseMainWindow() | Out-Null }
        $p | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
        $p | Where-Object { -not $_.HasExited } | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 3
    }
}
function Put([string]$from, [string]$to) {
    Copy-Item $from $to -Force
    if ((Get-FileHash $from).Hash -ne (Get-FileHash $to).Hash) { throw "$to differs from $from" }
}
if ((Games).Count) { throw "HighFleet is already running" }
Put $Cfg $Back
try {
    Log "waiting for $IdleSeconds s without mouse or keyboard"
    while ([Idle]::S() -lt $IdleSeconds) { Start-Sleep -Seconds 2 }
    $t = [IO.File]::ReadAllText($Back)
    foreach ($r in @(@('"autopilot_player": false', '"autopilot_player": true'), @('"test_unlimited_speed": false', '"test_unlimited_speed": true'), @('"test_draw_every": 1,', '"test_draw_every": 8,'))) {
        if (-not $t.Contains($r[0])) { throw "setting not found: $($r[0])" }
        $t = $t.Replace($r[0], $r[1])
    }
    [IO.File]::WriteAllText($Cfg, $t, (New-Object System.Text.UTF8Encoding $false))
    $n = 0; $bad = 0
    while ((Get-Date).AddMinutes(4) -lt $End -and -not (Test-Path (Join-Path $Dir "STOP"))) {
        $dll = if (($n % 4) -in 0, 3) { $A } else { $B }
        $n++
        Close-Ours
        if ((Foreign).Count) { Log "STOPPED: a game I did not start is running"; break }
        Put (Join-Path $Dir "$dll.dll") $Mod
        $t0 = Get-Date
        Start-Process (Join-Path $Game "Highfleet.exe") -WorkingDirectory $Game | Out-Null
        Log "series $n, dll $dll, game started"
        Start-Sleep -Seconds $TitleWaitSeconds
        Games | ForEach-Object { $script:Ours[$_.Id] = 1 }
        $left = ($End - (Get-Date)).TotalMinutes
        $status = "ok"
        try { & (Join-Path $PSScriptRoot "autotest.ps1") -Battles $Battles -TitleClick } catch { $status = "$_" -replace '[,\r\n]', ' ' }
        # the city copies started meanwhile belong to our game
        Games | Where-Object { $_.StartTime -gt $t0 } | ForEach-Object { $script:Ours[$_.Id] = 1 }
        $log = Get-ChildItem (Join-Path $Game "Modloader\logs") -Filter "Highfleet_*.log" | Where-Object { $_.LastWriteTime -gt $t0 } | Sort-Object Length | Select-Object -Last 1
        $done = if ($log) { (Select-String -Path $log.FullName -Pattern "ALLY SUMMARY" -SimpleMatch | Measure-Object).Count } else { 0 }
        Add-Content (Join-Path $Dir "runs.csv") ("{0},{1},{2:s},{3:s},{4},{5}" -f $dll, $done, $t0, (Get-Date), $status, $log.FullName)
        Log "SERIES $n END dll $dll battles $done status $status"
        if ($done -lt 1) { $bad++ } else { $bad = 0 }
        if ($bad -ge 3) { Log "STOPPED: 3 failed series in a row"; break }
    }
} finally {
    Close-Ours
    Put $Back $Cfg
    Put (Join-Path $Dir "$Keep.dll") $Mod
    Log "FINISHED: live settings and dll $Keep back in place"
}
