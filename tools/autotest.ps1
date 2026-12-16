# autotest.ps1: runs N Shipworks battles in a row, with hf_behavior's autopilot_player true (the game's AI flies the
# player's ship). Stereosourcil's steps (12/12/2026): Shipworks -> Save/Load -> Stereo -> Load -> Add x2 -> Test ->
# Difficulty 10 -> Fight -> lever -> swords; at the end Continuer, back to the Shipworks, loop from Test.
#
#   powershell -ExecutionPolicy Bypass -File tools\autotest.ps1 -Battles 5            (from the main menu)
#   powershell -ExecutionPolicy Bypass -File tools\autotest.ps1 -Battles 5 -NoSetup   (already in the Shipworks
#                                                                                       with the ships loaded)
#
# Screen 1920x1080, game full screen. The game warps the Windows cursor to the screen centre every frame and moves
# its own cursor by the distance the Windows cursor got from the centre (1:1 in screen pixels), clamped at the
# screen edges. So: push the cursor into the top-left corner, then move by the target's coordinates, then click at
# the centre. Moves go through mouse_event (the game does not see SetCursorPos).
# End of battle: hf_behavior's STRACK lines (4 per second of game time while a battle runs) stop for
# -QuietSeconds (hf_ally's "ALLY SUMMARY" only comes after Continuer).
param([int]$Battles = 3, [switch]$NoSetup, [switch]$InShipworks, [switch]$TitleClick, [int]$MaxBattleSeconds = 600, [string]$Ship = "Stereo",
    [int]$QuietSeconds = 2, [int]$StepMs = 25, [int]$FightLoadMs = 2000, [int]$StartTimeout = 20)

$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class HfIn {
    [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, IntPtr e);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, IntPtr extra);
    // Windows refuses SetForegroundWindow from a background process unless the last input came from it: an Alt
    // tap first lifts that lock.
    public static bool Bring(IntPtr h) {
        if (GetForegroundWindow() == h) return true;
        keybd_event(0x12, 0, 0, IntPtr.Zero); keybd_event(0x12, 0, 2, IntPtr.Zero);
        ShowWindow(h, 9);
        SetForegroundWindow(h);
        return GetForegroundWindow() == h;
    }
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    // The process's visible top-level window titled "HIGHFLEET v." (the Modloader console belongs to it too).
    public static IntPtr GameWindow(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p != pid || !IsWindowVisible(h)) return true;
            var sb = new System.Text.StringBuilder(256); GetWindowText(h, sb, 256);
            if (sb.ToString().StartsWith("HIGHFLEET v.")) { found = h; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static string ForegroundTitle() {
        var sb = new System.Text.StringBuilder(256); GetWindowText(GetForegroundWindow(), sb, 256); return sb.ToString();
    }
    public static void MoveAbs(int x, int y) {
        mouse_event(0x8001, (int)((x * 65535L + 960) / 1919), (int)((y * 65535L + 540) / 1079), 0, IntPtr.Zero);
    }
}
"@
[HfIn]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Drawing
$CX = 960; $CY = 540
$Logs = "E:\SteamLibrary\steamapps\common\HighFleet\Modloader\logs"

# Screen positions (pixels, 1920x1080), measured on 12/12/2026.
$P = @{
    Shipworks = @(1065, 709); SaveLoad = @(79, 45); Load = @(119, 860); Add = @(469, 45); Test = @(338, 45)
    DifficultyFill = @(198, 224); Fight = @(208, 699); Lever = @(264, 686); Swords = @(960, 957); Continue = @(959, 580)
}
# Rows of the Save/Load list (y of the first row 409, 21.07 px apart), in the game's order.
$ShipRows = @("Fenek", "Gepard", "Gladiator", "Intrepid", "Kormoran", "Lightning", "Longbow", "Navarin", "Nomad", "Rook",
    "Sevastopol", "Skylark", "Stereo Mk2", "Stereo Mk3", "Stereo", "Triumphant", "Voskhod X2", "Wanderer", "Yars")

function Log([string]$m) { Write-Host ("{0:HH:mm:ss} {1}" -f (Get-Date), $m) }
function Focus-Game {
    # The main game = the HighFleet process with a game window and the most memory (hf_coopmap's city copies are
    # small; the process also owns the Modloader console, which is not its main window).
    $game = Get-Process Highfleet -ErrorAction SilentlyContinue | Sort-Object WorkingSet64 -Descending | Select-Object -First 1
    if (-not $game) { throw "HighFleet is not running" }
    $h = [HfIn]::GameWindow([uint32]$game.Id)
    if ($h -eq [IntPtr]::Zero) { throw "HighFleet's window not found (pid $($game.Id))" }
    for ($i = 0; $i -lt 10; $i++) {
        if ([HfIn]::Bring($h)) { if ($i -gt 0) { Start-Sleep -Milliseconds 300 }; return }
        Start-Sleep -Milliseconds 300
    }
    throw "could not bring HighFleet's window to the front"
}
function Move-Game([int]$dx, [int]$dy) {
    while ($dx -ne 0 -or $dy -ne 0) {
        $sx = [math]::Max(-300, [math]::Min(300, $dx)); $sy = [math]::Max(-300, [math]::Min(300, $dy))
        [HfIn]::MoveAbs($CX + $sx, $CY + $sy)
        Start-Sleep -Milliseconds $StepMs
        $dx -= $sx; $dy -= $sy
    }
}
function Goto([int[]]$xy) { Move-Game -2400 -1400; Move-Game $xy[0] $xy[1] }
function Click([int[]]$xy, [int]$after = 1500) {
    Focus-Game
    Goto $xy
    [HfIn]::MoveAbs($CX, $CY); Start-Sleep -Milliseconds $StepMs
    [HfIn]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 60
    [HfIn]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds $after
}
# Click relative to the game cursor's last spot (no trip to the corner): $from is where the previous click went.
function Click-From([int[]]$from, [int[]]$xy, [int]$after) {
    Focus-Game
    Move-Game ($xy[0] - $from[0]) ($xy[1] - $from[1])
    [HfIn]::MoveAbs($CX, $CY); Start-Sleep -Milliseconds $StepMs
    [HfIn]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 40
    [HfIn]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds $after
}
function Drag([int[]]$xy, [int]$dx) {
    Focus-Game
    Goto $xy
    [HfIn]::MoveAbs($CX, $CY); Start-Sleep -Milliseconds $StepMs
    [HfIn]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 100
    Move-Game $dx 0; Start-Sleep -Milliseconds 100
    [HfIn]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 200
}
# A small grey picture of the screen (64 x 36): to see whether a click changed what the game shows.
function Screen-Sig {
    $full = New-Object System.Drawing.Bitmap 1920, 1080
    $g = [System.Drawing.Graphics]::FromImage($full)
    try { $g.CopyFromScreen(0, 0, 0, 0, $full.Size) } finally { $g.Dispose() }
    $small = New-Object System.Drawing.Bitmap $full, 64, 36
    $full.Dispose()
    $sig = New-Object byte[] (64 * 36)
    for ($y = 0; $y -lt 36; $y++) { for ($x = 0; $x -lt 64; $x++) {
        $c = $small.GetPixel($x, $y); $sig[$y * 64 + $x] = [byte](($c.R + $c.G + $c.B) / 3) } }
    $small.Dispose()
    return ,$sig
}
function Sig-Diff($a, $b) { $t = 0; for ($i = 0; $i -lt $a.Length; $i++) { $t += [math]::Abs([int]$a[$i] - [int]$b[$i]) }; $t / $a.Length }
# Stereosourcil (14/12): make sure the game's window is in front and that the clicks act on it before going on. Click, then
# check the screen changed (mean grey difference > $MinChange); else click again (up to $tries).
function Click-Checked([int[]]$xy, [int]$after, [string]$what, [int]$tries = 6, [double]$MinChange = 6.0) {
    for ($i = 1; $i -le $tries; $i++) {
        Focus-Game
        $title = [HfIn]::ForegroundTitle()
        if (-not $title.StartsWith("HIGHFLEET v.")) { Log "${what}: foreground is '$title', not the game; retry"; Start-Sleep -Seconds 2; continue }
        $before = Screen-Sig
        Click $xy $after
        $d = Sig-Diff $before (Screen-Sig)
        Log ("{0}: click {1}, screen change {2:N1}" -f $what, $i, $d)
        if ($d -gt $MinChange) { return }
    }
    throw "${what}: the screen did not change after $tries clicks"
}

# Time stamp of the last STRACK line in the newest log (reads only the end of the file), or $null.
function Last-Strack {
    $log = Get-ChildItem $Logs -Filter "Highfleet_*.log" | Sort-Object LastWriteTime | Select-Object -Last 1
    $fs = [System.IO.File]::Open($log.FullName, 'Open', 'Read', 'ReadWrite')
    try {
        $n = [math]::Min($fs.Length, 400000); $fs.Seek(-$n, 'End') | Out-Null
        $buf = New-Object byte[] $n; $fs.Read($buf, 0, $n) | Out-Null
    } finally { $fs.Close() }
    $text = [System.Text.Encoding]::UTF8.GetString($buf)
    $m = [regex]::Matches($text, '(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d) \[(?:hf_behavior|hf_elite_pilots?)\] INFO (?:hf_behavior|hf_elite_pilots?): STRACK')
    if ($m.Count -eq 0) { return $null }
    [datetime]::ParseExact($m[$m.Count - 1].Groups[1].Value, "yyyy-MM-ddTHH:mm:ss", $null)
}

# Squad size on the last hf_ally SUMMARY line ("squad N"), or 0.
function Last-Squad {
    $log = Get-ChildItem $Logs -Filter "Highfleet_*.log" | Sort-Object LastWriteTime | Select-Object -Last 1
    $m = Select-String -Path $log.FullName -Pattern "ALLY SUMMARY.*squad (\d+)" | Select-Object -Last 1
    if ($m) { [int]$m.Matches[0].Groups[1].Value } else { 0 }
}

# Number of hf_ally "ALLY SUMMARY" lines in the newest log: one more appears right after Continuer is taken.
function Summaries {
    $log = Get-ChildItem $Logs -Filter "Highfleet_*.log" | Sort-Object LastWriteTime | Select-Object -Last 1
    (Select-String -Path $log.FullName -Pattern "ALLY SUMMARY" -SimpleMatch | Measure-Object).Count
}

if ($TitleClick) {
    # Title screen ("press mouse button"): any click opens the main menu. The centre is not a menu entry here.
    # Stereosourcil (14/12): first be sure the game's window has the clicks, then one click anywhere opens the main menu.
    Log "title screen click"
    Click-Checked @($CX, $CY) 6000 "title screen"
}
if (-not $NoSetup) {
    Log "setup: Shipworks, $Ship, Add x2"
    if (-not $InShipworks) { Click-Checked $P.Shipworks 4000 "Shipworks" }
    Click $P.SaveLoad 800
    $row = [array]::IndexOf($ShipRows, $Ship)
    if ($row -lt 0) { throw "ship $Ship not in the list" }
    Click @(198, [int](409 + 21.07 * $row)) 400
    Click $P.Load 1500
    # 15/12: one Add click was lost (1 ally per battle for a whole run). Each Add is checked by a screen change;
    # the squad size is checked again on the first battle's SUMMARY line.
    Click-Checked $P.Add 700 "Add 1" 3 1.0
    Click-Checked $P.Add 3000 "Add 2" 3 1.0   # first battle after a launch failed 3 times when Test came right after Add
}

$retries = 0
for ($b = 1; $b -le $Battles; $b++) {
    Log "battle $b / ${Battles}: Test, difficulty 10, Fight"
    Click $P.Test 800
    Drag $P.DifficultyFill 400
    Click $P.Fight $FightLoadMs
    # Lever, then swords, again until the battle runs (STRACK lines): early clicks on a screen still loading do nothing.
    $start = Get-Date
    # Always through the corner: relative moves (Click-From) got lost during loading on 12/12 14:03 and the clicks hit
    # other buttons (hf_coopmap started city copies).
    for ($try = 1; $try -le 12; $try++) {
        Click $P.Lever 300
        Click $P.Swords 500
        $last = Last-Strack
        if ($last -and $last -ge $start) { break }
    }
    Log "lever + swords ($try tries)"
    $seen = $false
    while ($true) {
        if (((Get-Date) - $start).TotalSeconds -gt $MaxBattleSeconds) { throw "battle $b did not end within $MaxBattleSeconds s" }
        Start-Sleep -Seconds 1
        $last = Last-Strack
        if ($last -and $last -ge $start.AddSeconds(-1)) { $seen = $true }
        if ($seen -and ((Get-Date) - $last).TotalSeconds -gt $QuietSeconds) { break }
        if (-not $seen -and ((Get-Date) - $start).TotalSeconds -gt $StartTimeout) { break }
    }
    if (-not $seen) {
        # A click missed (usually Continuer on a screen not ready yet): the victory screen is still up. Continuer, redo.
        $retries++
        if ($retries -gt 3) { throw "battle $b never started (3 retries)" }
        Log "battle $b not started after $StartTimeout s: Continuer and retry ($retries)"
        Click $P.Continue 4000
        $b--
        continue
    }
    $retries = 0
    Log ("battle $b over after {0:N0} s, Continuer" -f ((Get-Date) - $start).TotalSeconds)
    # The victory screen comes a few seconds after the last STRACK line: click Continuer until hf_ally's SUMMARY
    # line shows it was taken (a click before the screen is up does nothing).
    $before = Summaries
    for ($try = 1; $try -le 15; $try++) {
        Click $P.Continue 700
        if ((Summaries) -gt $before) { break }
    }
    if ($b -eq 1 -and -not $NoSetup) {
        $squad = Last-Squad
        Log "squad on battle 1: $squad"
        if ($squad -ne 3) { throw "squad $squad on battle 1, expected 3 (player + 2 allies): an Add click was lost" }
    }
    Start-Sleep -Milliseconds 1500
}
Log "done"
