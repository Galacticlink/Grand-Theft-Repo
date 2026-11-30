# Starts your own copy of the title on foxhound with the settings tested on an RTX 4070 SUPER (Series X profile,
# 2560x1440 output, DLSS Quality when NVIDIA Streamline is set up).
#
#   .\scripts\play-foxhound.ps1 -Exe 'D:\MyDump\game_scarlett_master.exe'
#   .\scripts\play-foxhound.ps1 -Exe ... -Dlss off            the title's own upscaling, no DLSS
#   .\scripts\play-foxhound.ps1 -Exe ... -Dlss balanced -FrameGen
#   .\scripts\play-foxhound.ps1 -Exe ... -SeriesS             Series S profile (1280x720 inside, faster, softer)
#   .\scripts\play-foxhound.ps1 -Exe ... -Build diag          diagnostics build (slower; captures, timelines)
#   .\scripts\play-foxhound.ps1 -Exe ... -More @{VICTORY_AMBIENT_SPECULAR='0'}   add or override switches
#
# In the game, F1 opens a settings menu (arrow keys pick and change, Enter does it). What it saves goes to
# victory-settings.txt in the repository's folder and is applied here at every start, over the options above;
# delete that file to go back to them.
#
# Build first (README). Run from a normal window, not as administrator. Each run writes a log to
# %LOCALAPPDATA%\victory\logs. Every VICTORY_... switch is described in a comment where the code reads it.
param(
    [Parameter(Mandatory)][string]$Exe,
    [ValidateSet('diag', 'release', 'fast')][string]$Build = 'release',
    [switch]$SeriesS,
    # 1440: output and scene 2560x1440 (Series X, the image is patched); 1080to1440: scene 1920x1080 upscaled by
    # the title; 4k: the stock Series X output (3840x2160).
    [ValidateSet('1440', '1080to1440', '4k')][string]$Res = '1440',
    # DLSS Super Resolution in place of the title's upscaling; needs NVIDIA Streamline (README).
    [ValidateSet('off', 'dlaa', 'quality', 'balanced', 'performance', 'ultraperformance')][string]$Dlss = 'quality',
    # DLSS Frame Generation (RTX 40 or later, hardware-accelerated GPU scheduling on); needs DLSS.
    [switch]$FrameGen,
    # Frames shown for each one rendered with -FrameGen: 2 to 6 (more than 2 needs an RTX 50; the layer asks the
    # driver how many this card does and gives no more).
    [ValidateRange(2, 6)][int]$FrameGenX = 2,
    # Frame generation is made ready at every start with Streamline, on or off, so that the F1 menu switches it
    # and changes its amount while playing. -NoFrameGenReady: only with -FrameGen, as before.
    [switch]$NoFrameGenReady,
    # Frames begin every 1/Fps s whatever the title asks (it asks 1/30). 1000, the default: no cap, a frame
    # begins as soon as the last is done. 30: the title's own rate.
    [ValidateRange(1, 1000)][int]$Fps = 1000,
    # -Fps also gives the title its own frame rate (VICTORY_FRAME_INTERVAL_MS), so that its simulation steps by the
    # time that passed: with only our clock faster, each frame still moved game time 1/30 s and above 30 fps the game
    # ran fast. -FixedStep: our clock alone (VICTORY_FRAME_INTERVAL_US), as before.
    [switch]$FixedStep,
    [hashtable]$More = @{}
)
$repo = Split-Path $PSScriptRoot -Parent
# What the F1 menu saved: its own choices (VICTORY_MENU_...) stand in for this script's options, and its
# switches go over the settings below. An empty value unsets a switch.
$menuFile = Join-Path $repo 'victory-settings.txt'
$menu = [ordered]@{}
if (Test-Path -LiteralPath $menuFile) {
    foreach ($line in Get-Content -LiteralPath $menuFile) {
        if ($line -match '^\s*(VICTORY_[A-Z0-9_]+)\s*=(.*)$') { $menu[$Matches[1]] = $Matches[2].Trim() }
    }
}
# Julio's bench runs: the menu's own choices (VICTORY_MENU_RES, VICTORY_MENU_DLSS, ...) can be tried from bench_switches.txt too.
if ($env:JULIO_BENCH) {
    $benchMenu = if ($env:JULIO_BENCH_SWITCHES) { $env:JULIO_BENCH_SWITCHES } else { 'D:\Games\GTA6\bench_switches.txt' }
    if (Test-Path -LiteralPath $benchMenu) {
        foreach ($line in Get-Content -LiteralPath $benchMenu) {
            if ($line -match '^\s*(VICTORY_MENU_[A-Z0-9_]+)\s*=(.*)$') { $menu[$Matches[1]] = $Matches[2].Trim() }
        }
    }
}
$fpsWanted = $Fps
if ($menu.Contains('VICTORY_MENU_CONSOLE')) { $SeriesS = $menu['VICTORY_MENU_CONSOLE'] -eq 'series-s' }
# What the launcher's hardware scan picked for this PC (scripts\hardware-scan.ps1): DLSS by the card's class, frame
# generation only on an RTX 40 or later. Options given here and the F1 menu's choices go over them.
$hw = @{}
$hwFile = Join-Path $repo 'hardware.txt'
if (Test-Path -LiteralPath $hwFile) {
    foreach ($line in Get-Content -LiteralPath $hwFile) { if ($line -match '^([A-Z_]+)=(.*)$') { $hw[$Matches[1]] = $Matches[2] } }
}
if (-not $PSBoundParameters.ContainsKey('Dlss') -and $hw['DLSS'] -in 'off', 'quality', 'balanced', 'performance') { $Dlss = $hw['DLSS'] }
if ($hw['FRAMEGEN'] -eq 'False') { $NoFrameGenReady = [switch]$true; if (-not $PSBoundParameters.ContainsKey('FrameGen')) { $FrameGen = [switch]$false } }
if ($menu['VICTORY_MENU_RES'] -in '1440', '1080to1440', '4k') { $Res = $menu['VICTORY_MENU_RES'] }
if ($menu['VICTORY_MENU_DLSS'] -in 'off', 'dlaa', 'quality', 'balanced', 'performance', 'ultraperformance') { $Dlss = $menu['VICTORY_MENU_DLSS'] }
$timesWanted = $FrameGenX
if ($menu.Contains('VICTORY_MENU_FRAMEGEN')) {
    # 0: off; 2 to 6: that many frames shown for each one rendered (1, from an older file: 2).
    $FrameGen = $menu['VICTORY_MENU_FRAMEGEN'] -match '^[1-6]$'
    if ($menu['VICTORY_MENU_FRAMEGEN'] -match '^[2-6]$') { $timesWanted = [int]$menu['VICTORY_MENU_FRAMEGEN'] }
}
if ($menu['VICTORY_MENU_FPS'] -match '^\d+$' -and [int]$menu['VICTORY_MENU_FPS'] -ge 1 -and [int]$menu['VICTORY_MENU_FPS'] -le 1000) { $fpsWanted = [int]$menu['VICTORY_MENU_FPS'] }
$settings = @{
    # Submission and copy machinery. (VICTORY_CARD_AWAKE no longer: measured slower in the game, 19.0 against 17.4 fps
    # on an RTX 4070 Ti SUPER, trustno1-coder/VIctory-NVIDIA 42c064de7.)
    VICTORY_THIN = '1'; VICTORY_JOIN_PARTS = '8'; VICTORY_RELAY = '2'; VICTORY_RELAY_COPY = '1'; VICTORY_WIDE_BACK = '1'
    VICTORY_CARD_REHASH_RUNS = '1'; VICTORY_JOIN_COPIES = '1'; VICTORY_CARD_STEPS = '2'
    VICTORY_CARD_BUFFERS_MIN_KB = '64'; VICTORY_INDIRECT_WINDOW = '1'; VICTORY_INDIRECT_BATCH = '2'
    VICTORY_UPLOAD_AHEAD = '1'; VICTORY_SHOW_AFTER = '1'; VICTORY_MAP_THREADS = '1'
    # Card copies' CPU sides in pageable memory, not the driver's upload heaps (Julio's play of 11/29 02:38: smooth,
    # 2 GB of them pageable, 17.2 fps; VIctory-NVIDIA #1823). The F1 menu's PAGEABLE COPIES OFF sets 0.
    VICTORY_CARD_CPU_HEAP = '1'
    # Windows of title memory outside buffers on a 1 MiB grid, not 4 MiB (Julio's plays of 11/29: 4 MiB held 2.2-5.5 GB
    # and grew, 1 MiB about 2.1 GB and steady; preparing 40.4 -> 31.5 ms a frame, copies 20.4 -> 14.1 ms, 22-24 fps;
    # 256 KiB was slower, 36.6 ms). The F1 menu's MEMORY WINDOW SIZE changes it.
    VICTORY_WINDOW_KB = '1024'
    # Shader writes into big write-combined copies stay on the card (-5 ms a frame)
    VICTORY_WC_NO_BACK = '1'; VICTORY_WC_NO_BACK_MIN_KB = '1024'
    # The title's page-mapping copies kept without Windows views (no cutscene freezes at scene cuts)
    VICTORY_SOFT_VIEWS = 'copies'
    # Textures: pool with no blocks made ahead, 16 ms a pass, no catch-up; auto selects on-demand levels for <=8 GiB budgets
    VICTORY_TEXTURE_POOL = '1'; VICTORY_RIPE_BLOCKS = '0'; VICTORY_TEXTURE_NO_WAIT = '1'; VICTORY_TEXTURE_CATCHUP = '0'
    VICTORY_TEXTURE_STAGE_MS = '16'; VICTORY_LEVELS_ON_DEMAND = 'auto'
    VICTORY_PRELUDE_UPLOADS = '1'; VICTORY_SHOW_NEW_LATER = '1'; VICTORY_POOL_SMALL = '0'; VICTORY_TABLED_REREAD = '1'
    VICTORY_QUEUE_HOST_TEXTURES = '0'
    # Descriptor heaps' records
    VICTORY_HEAP_SYNC_FIRST = '1'; VICTORY_SYNC_IN_PLACE = '1'; VICTORY_SPANS_QUICK = '1'; VICTORY_SYNC_FINE = '1'
    VICTORY_HEAP_SYNC_AT_SUBMIT = '1'
    # Light without the title's ray tracing: an estimate of indirect light and of reflections
    VICTORY_AMBIENT = '0.8'; VICTORY_AMBIENT_AIR = '1.5'; VICTORY_AMBIENT_SPECULAR = '0.5'
    # Pixel programs keep the console's early depth test
    VICTORY_EARLY_DEPTH = '1'
    # Left out: the decal heap's defragmentation (5.6 ms of GPU a frame) and the heat-haze pass (smeared blocks)
    VICTORY_LEAVE_OUT = '02384a60fda6f2d0,731a39171b568298'
    # Pipelines the title makes are written down, so `victory warm` can make them ahead
    VICTORY_PIPELINE_BOOK = '1'
    # --- Julio's fixes (Galacticlink/Grand-Theft-Repo) ---
    # Faces: 196,608 dynamic slots (2^18 left the title too few: skin textures picked by index went missing).
    VICTORY_DYNAMIC_SLOTS = '196608'
    # Rainbow and wrong textures on skin and shirts: texture refreshes wait for the runtime's remapping, and textures
    # that change after their upload are looked at again every 300 frames.
    VICTORY_RECHECK_EVERY = '300'
}
$settings.VICTORY_TEXTURE_NO_WAIT = '0'
# Julio: DLSS's transformer model (K): sharper, less shimmer and flicker than the older default (F1: DLSS MODEL).
$settings.VICTORY_DLSS_PRESET = 'k'
# Julio: textures load faster after a scene change: with a backlog of 1,024 slots and more (4,405 were due, the
# oldest 36 frames late), three times the bytes and the time a pass until it drains (16 ms a pass otherwise).
$settings.VICTORY_TEXTURE_CATCHUP = '1'
# Julio's profile runs (Profile GTA 6.bat): where the process's time goes, sampled (victory-loader profile.rs).
if ($env:JULIO_PROFILE) { $settings.VICTORY_PROFILE = $env:JULIO_PROFILE }
# Julio's unattended bench runs (Bench GTA 6.bat): Enter (A on the stand-in pad) every 5 s from 15 s to 4 minutes,
# past the profile picker and the start screen into the saved game; the launcher ends the run after 7 minutes.
if ($env:JULIO_BENCH) { $settings.VICTORY_KEYS = '10:Enter,15:Enter,20:Enter,25:Enter,30:Enter,35:Enter,40:Enter,45:Enter,50:Enter,55:Enter,60:Enter,65:Enter,70:Enter,75:Enter,80:Enter,85:Enter,90:Enter,95:Enter,100:Enter,105:Enter,110:Enter,115:Enter,120:Enter,125:Enter,130:Enter,135:Enter,140:Enter,145:Enter,150:Enter,155:Enter,160:Enter,165:Enter,170:Enter' }
# Fog no brighter than the light around (the jail cell flashbanged at 1.5).
$settings.VICTORY_AMBIENT_AIR = '1.0'
# No milky fog where the room is darker than its recent history (El1xr / trustno1 #1930).
$settings.VICTORY_AMBIENT_AIR_LOCAL = ''
# The game's window starts maximized (F1 or the window's own button can restore it).
$settings.VICTORY_WINDOW_MAXIMIZED = '1'
# Refreshes of copies known to copy nothing sifted out on all threads first (trustno1-coder's 4e42a1d8e, c2aaf907f):
# Julio's runs of 11/29 spent 15-30 ms a frame on refreshes, nine in ten of them copying nothing.
# Rays miss every node while the structure builder is off: unbuilt structures gave false hits, purple/magenta plants
# and (likely) black ground (trustno1-coder 0721b910b, Julio's drive of 11/29 22:10).
$settings.VICTORY_BVH_MISS = '1'
# The window's icon: victory-icon.ico in the repository folder or beside the game's folder (kept out of the repository).
foreach ($ico in @((Join-Path $repo 'victory-icon.ico'), (Join-Path (Split-Path (Split-Path $Exe -Parent) -Parent) 'victory-icon.ico'))) {
    if (Test-Path -LiteralPath $ico) { $settings.VICTORY_WINDOW_ICON = $ico; break }
}
$settings.VICTORY_FRONT_SIFT = '1'
$settings.VICTORY_FLUSH_SIFT = '1'

# --- Julio: a memory profile for PCs with less RAM or video memory (F1 menu: ENGINE, MEMORY PROFILE) ---
# AUTO picks LOW under 24 GB of RAM or 10 GB of video memory. LOW: title memory windows go into the card's memory the
# CPU writes to (less RAM; 16 GB PCs ran out without it), the textures keep to 80% of the card's budget, the card
# copies of title buffers to 512 MB, and frame generation (which needs its own room on the card) only if asked.
$ramGB = try { [math]::Round((Get-CimInstance Win32_ComputerSystem -ErrorAction Stop).TotalPhysicalMemory / 1GB) } catch { 0 }
$vramGB = 0
try {
    Get-ChildItem 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}' -ErrorAction Stop |
        ForEach-Object { $m = (Get-ItemProperty $_.PSPath -Name 'HardwareInformation.qwMemorySize' -ErrorAction SilentlyContinue).'HardwareInformation.qwMemorySize'; if ($m) { $vramGB = [math]::Max($vramGB, [math]::Round([double]$m / 1GB)) } }
} catch {}
$memProfile = if ($menu['VICTORY_MENU_MEMORY'] -in 'low', 'normal') { $menu['VICTORY_MENU_MEMORY'] } elseif (($ramGB -gt 0 -and $ramGB -lt 24) -or ($vramGB -gt 0 -and $vramGB -lt 10)) { 'low' } else { 'normal' }
Write-Host "This PC: $ramGB GB RAM, $vramGB GB video memory: memory profile $memProfile"
if ($memProfile -eq 'low') {
    if ($vramGB -ge 8) { $settings.VICTORY_WINDOWS_BAR_MB = '2048' }
    $settings.VICTORY_TEXTURE_ROOM_PERCENT = '80'
    $settings.VICTORY_CARD_BUFFERS_MB = '512'
}
# PCs with 16 GB of RAM or less: the host copies of title memory are cut on a 1 MiB grid, and an ask without a
# length (a root view) takes its 4 MiB cell from its own 256 KiB step on, not from the cell's start. Measured on an
# RTX 5060 Laptop (8 GB) with 16 GB of RAM, Series S, the prison's day room (diagnostics build, memory line): the
# windows 3,400 -> 2,598 MB, of them those asked for without a length 2,732 -> 980 MB, the card's share of the PC's
# memory 6.0 -> 5.2 GB, and the slowest tenth of seconds 3.7 -> 11.9 fps (median 14.0 -> 14.4); release build,
# median 16.0 -> 16.4 fps. -More @{VICTORY_WINDOW_KB='4096'} restores the 4 MiB grid.
$ramGb = try { (Get-CimInstance Win32_ComputerSystem -ErrorAction Stop).TotalPhysicalMemory / 1GB } catch { 0 }
if ($ramGb -gt 0 -and $ramGb -le 16.5) {
    $settings.VICTORY_WINDOW_KB = '1024'; $settings.VICTORY_WINDOW_TAILS = '1'
}
if (-not $SeriesS) {
    if ($Res -eq '1440') { $settings.VICTORY_NATIVE_1440P = '1' }
    elseif ($Res -eq '1080to1440') { $settings.VICTORY_RENDER_1080P = '1' }
}
if ($Dlss -ne 'off') {
    # NVIDIA's files: where VICTORY_STREAMLINE_DIR says, else where Get-NVIDIA-DLSS.cmd puts them.
    $sl = if ($env:VICTORY_STREAMLINE_DIR) { $env:VICTORY_STREAMLINE_DIR } else { Join-Path $repo 'nvidia-sdk\Streamline\bin\x64' }
    if (Test-Path (Join-Path $sl 'sl.interposer.dll')) {
        $settings.VICTORY_DLSS = '1'; $settings.VICTORY_DLSS_MODE = $Dlss; $settings.VICTORY_STREAMLINE_DIR = $sl
        if ($FrameGen) { $settings.VICTORY_FRAMEGEN = '1'; $settings.VICTORY_FRAMEGEN_X = [string]$timesWanted }
        elseif (-not $NoFrameGenReady) { $settings.VICTORY_FRAMEGEN = '1'; $settings.VICTORY_FRAMEGEN_X = '0' }   # ready, off
        # Frame generation takes 1.5 to 2 GB of the card's memory, which the layer otherwise fills with textures up
        # to nine tenths of its budget (on a 12 GB card it then ran out: no generated frames). On from the start, it
        # is left a fifth of the budget; ready but off, a little less is held back.
        if ($settings.VICTORY_FRAMEGEN -eq '1') { $settings.VICTORY_TEXTURE_ROOM_PERCENT = if ($FrameGen) { '80' } else { '86' } }
    } else {
        Write-Host "No NVIDIA files in ${sl}: running without DLSS and frame generation. Get-NVIDIA-DLSS.cmd in the"
        Write-Host "repository folder fetches them from NVIDIA once (about 70 MB); VICTORY_STREAMLINE_DIR names another folder."
    }
}
if ($FixedStep) { $settings.VICTORY_FRAME_INTERVAL_US = [string][int][math]::Round(1000000 / $fpsWanted) }
elseif ($fpsWanted -ge 1000) {
    # No wait of ours, and the title told 59 (not its "no limit", which halves a per-frame scale of its own):
    # real speed from 15 to 59 rendered frames a second, measured 0.985x at 30-36.
    $settings.VICTORY_FRAME_INTERVAL_MS = '0'; $settings.VICTORY_TITLE_FPS = '59'
}
else { $settings.VICTORY_FRAME_INTERVAL_MS = ([math]::Round(1000 / $fpsWanted, 3)).ToString([Globalization.CultureInfo]::InvariantCulture) }
foreach ($k in $menu.Keys) {
    if ($k -like 'VICTORY_MENU_*') { continue }
    if ($menu[$k]) { $settings[$k] = $menu[$k] } else { $settings.Remove($k) }
}
# Texture use tracked unless the menu says 0 (TRACK TEXTURE USE): without it textures picked by index never go, and
# the card ran 1.5 GB past its budget with the ground black in patches (Julio's drive of 2026-11-29 20:12).
if (-not $settings.Contains('VICTORY_SAMPLED_MARKS')) { $settings.VICTORY_SAMPLED_MARKS = '1' }
# The title's write faults open their blocks without the guards' lock: on Julio's PC (bench run 60, 2026-11-30) the
# submitting thread's preparing went from 43.3-44.8 ms a frame to 40.8, the mean 16-17.4 fps to 18.1, no errors.
if (-not $settings.Contains('VICTORY_FAULT_UNLOCKED')) { $settings.VICTORY_FAULT_UNLOCKED = '1' }
# The mod menu (F2; Leila's): player, vehicles, world, teleport, info. VICTORY_LEILA_MENU=0 in settings: off.
if (-not $settings.Contains('VICTORY_LEILA_MENU')) { $settings.VICTORY_LEILA_MENU = '1' }
foreach ($k in $More.Keys) { $settings[$k] = $More[$k] }
# Julio's overnight bench runs: switches to try, one KEY=value a line, from bench_switches.txt beside the game folder.
if ($env:JULIO_BENCH) {
    $benchFile = if ($env:JULIO_BENCH_SWITCHES) { $env:JULIO_BENCH_SWITCHES } else { 'D:\Games\GTA6\bench_switches.txt' }
    if (Test-Path -LiteralPath $benchFile) {
        foreach ($line in Get-Content -LiteralPath $benchFile) {
            if ($line -match '^\s*(VICTORY_[A-Z0-9_]+)\s*=(.*)$') {
                if ($Matches[2].Trim()) { $settings[$Matches[1]] = $Matches[2].Trim() } else { $settings.Remove($Matches[1]) }
            }
        }
    }
}
$console = if ($SeriesS) { 'series-s' } else { 'series-x' }
# For the menu: what it shows as the current choices, where it saves, and how it starts the game again
# (-More is not carried over a restart from the menu).
$settings.VICTORY_MENU_CONSOLE = $console
$settings.VICTORY_MENU_RES = $Res
$settings.VICTORY_MENU_DLSS = if ($settings.VICTORY_DLSS -eq '1') { $Dlss } else { 'off' }
$settings.VICTORY_MENU_FRAMEGEN = if ($settings.VICTORY_FRAMEGEN -eq '1') { [string]$settings.VICTORY_FRAMEGEN_X } else { '0' }
$settings.VICTORY_MENU_FPS = [string]$fpsWanted
$settings.VICTORY_MENU_FILE = $menuFile
$settings.VICTORY_MENU_PLAY = $MyInvocation.MyCommand.Path
$settings.VICTORY_MENU_ARGS = "-Exe '$($Exe -replace "'", "''")' -Build $Build$(if ($NoFrameGenReady) { ' -NoFrameGenReady' })$(if ($FixedStep) { ' -FixedStep' })"

$victory = Join-Path $repo "target\$Build\victory.exe"
if (-not (Test-Path $victory)) {
    # Not built yet: built here, once.
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { Write-Host "No $victory, and no cargo to build it with: install Rust (README), then start this again."; return }
    Write-Host 'Building the layer (a few minutes the first time) ...'
    Push-Location $repo
    try {
        if ($Build -eq 'diag') { cargo build --locked --profile diag -p victory --features diagnostics }
        elseif ($Build -eq 'fast') { $env:RUSTFLAGS = '-Ctarget-cpu=native'; cargo build --locked --profile fast -p victory; $env:RUSTFLAGS = $null }
        else { cargo build --release --locked -p victory }
    } finally { Pop-Location }
    if (-not (Test-Path $victory)) { Write-Host "The build did not make $victory."; return }
}
if (-not (Test-Path -LiteralPath $Exe)) { Write-Host "No $Exe."; return }
# The optional ReShade host has its own application directory. DXGI and its
# add-ons are discovered next to that executable, including at process start.
# For an RTX 40, install the full add-on edition of ReShade and the optional
# mavismmg/MFGAdaUnlock-RenoDx add-on in target/<build>/ada-mfg. In a new
# PowerShell session set $env:GTA6_ADA_MFG='1' and $env:GTA6_FRAMEGEN_X='4',
# then run .\PLAY_FRAMEGEN.cmd 3. The multiplier override accepts 2 through 6.
if ($env:GTA6_ADA_MFG -eq '1') {
    $hostDir = Join-Path $repo "target\$Build\ada-mfg"
    foreach ($file in 'dxgi.dll', 'renodx-mfgunlock.addon64') {
        if (-not (Test-Path -LiteralPath (Join-Path $hostDir $file) -PathType Leaf)) {
            throw "The optional Ada MFG host is missing $file in $hostDir"
        }
    }
    $hostExe = Join-Path $hostDir 'victory.exe'
    if (-not (Test-Path -LiteralPath $hostExe) -or (Get-FileHash $victory).Hash -ne (Get-FileHash $hostExe).Hash) {
        Copy-Item -LiteralPath $victory -Destination $hostExe -Force -ErrorAction Stop
    }
    $victory = $hostExe
}
# Switches left over in this window are cleared; path settings stay (victory.toml gives them otherwise).
$paths = 'VICTORY_CONFIG', 'VICTORY_GAME_DIR', 'VICTORY_CACHE_DIR', 'VICTORY_DATA_DIR', 'VICTORY_STREAMLINE_DIR'
Get-ChildItem Env:VICTORY_* -ErrorAction SilentlyContinue | Where-Object { $_.Name -notin $paths } | ForEach-Object { Remove-Item "Env:$($_.Name)" }
foreach ($k in $settings.Keys) { Set-Item "Env:$k" $settings[$k] }

$logs = Join-Path $env:LOCALAPPDATA 'victory\logs'; New-Item -ItemType Directory -Force $logs | Out-Null
# Only the newest five logs are kept (each run's is 10 MB to several GB; on 2026-11-28 the C: drive filled up and
# the failed write ended the game). The launcher keeps a copy of the newest on D: (game_log.txt) too.
Get-ChildItem -LiteralPath $logs -Filter 'foxhound-*.log' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending |
    Select-Object -Skip 4 | Remove-Item -Force -ErrorAction SilentlyContinue
$log = Join-Path $logs ('foxhound-{0:yyyyMMdd-HHmmss}.log' -f (Get-Date))
$writer = [IO.StreamWriter]::new($log, $false, [Text.UTF8Encoding]::new($false)); $writer.AutoFlush = $true
$writer.WriteLine("# console=$console build=$Build switches: " + (($settings.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name)=$($_.Value)" }) -join ' '))
Write-Host "Log: $log"
Push-Location $repo   # victory.toml is read from here
# A log that cannot be written any more (a full drive) stops being written; the game goes on.
$logOk = $true
try { & $victory run $Exe --console $console --execute 2>&1 | ForEach-Object {
        $line = "$_"
        if ($logOk) { try { $writer.WriteLine($line) } catch { $logOk = $false; Write-Host "The log at $log could not be written any more (drive full?): $($_.Exception.Message)" } }
        $line
    } }
finally { Pop-Location; try { $writer.Dispose() } catch {} }
