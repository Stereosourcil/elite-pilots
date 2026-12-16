# One tuning iteration, unattended: close the game, install the freshly built hf_behavior.dll (byte-compared), start
# the game, click through the title screen, then autotest.ps1 (Shipworks setup + N battles).
#   powershell -ExecutionPolicy Bypass -File tools\iterate.ps1 -Battles 10
# Stereosourcil asked for this loop on 12/12/2026 ("analyse automatiquement et réinstalle et relance les essais").
param([int]$Battles = 10, [int]$TitleWaitSeconds = 35)

$ErrorActionPreference = "Stop"
$Game = "E:\SteamLibrary\steamapps\common\HighFleet"
$Built = Join-Path $PSScriptRoot "..\target\release\hf_elite_pilots.dll"
$Installed = Join-Path $Game "Modloader\mods\hf_elite_pilots.dll"
function Log([string]$m) { Write-Host ("{0:HH:mm:ss} {1}" -f (Get-Date), $m) }

# 1. Close the game (the window first, then the process).
$p = Get-Process Highfleet -ErrorAction SilentlyContinue
if ($p) {
    Log "closing the game (pid $($p.Id))"
    $p | ForEach-Object { $_.CloseMainWindow() | Out-Null }
    $p | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
    Get-Process Highfleet -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 3
}
if (Get-Process Highfleet -ErrorAction SilentlyContinue) { throw "the game is still running" }

# 2. Install and compare byte for byte.
Copy-Item $Built $Installed -Force
$a = [IO.File]::ReadAllBytes((Resolve-Path $Built)); $b = [IO.File]::ReadAllBytes($Installed)
if ($a.Length -ne $b.Length -or -not [Linq.Enumerable]::SequenceEqual($a, $b)) { throw "installed DLL differs from the build" }
Log "installed hf_elite_pilots.dll ($($a.Length) bytes, identical)"

# 3. Start the game, click the title screen ("press mouse button"), then autotest's setup from the main menu.
Start-Process (Join-Path $Game "Highfleet.exe") -WorkingDirectory $Game | Out-Null
Log "game started, waiting $TitleWaitSeconds s for the title screen"
Start-Sleep -Seconds $TitleWaitSeconds
$auto = Join-Path $PSScriptRoot "autotest.ps1"
& $auto -Battles $Battles -TitleClick
