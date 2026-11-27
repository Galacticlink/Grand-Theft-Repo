@echo off
title GTA 6 - Ours, PROFILING run (diagnostics build)
setlocal
set "REPO=D:\Games\VIctory-ours"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "LOG=D:\Games\GTA6\profile_log.txt"
set "BLOG=D:\Games\GTA6\profile_build_log.txt"
taskkill /f /im victory.exe >nul 2>&1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%REPO%" mkdir "%REPO%"
where git >nul 2>&1 && (
  echo Getting the newest version from GitHub ^(Galacticlink/gta6-victor^)...
  pushd "%REPO%"
  if not exist ".git" (
    git init -q -b main
    git remote add origin https://github.com/Galacticlink/gta6-victor.git
  )
  git fetch -q origin main && git reset -q --hard origin/main && echo Up to date: & git log -1 --format="  %%h %%s"
  copy /y "launchers\*.bat" "D:\Games\GTA6\" >nul
  copy /y "launchers\*.reg" "D:\Games\GTA6\" >nul
  popd
) || (
  echo Git not found: unpacking ours-src.zip instead...
  tar -xf "D:\Games\GTA6\ours-src.zip" -C "D:\Games" || (echo UNPACK FAILED & pause & exit /b 1)
)
if not exist "%REPO%\target\diag" (
  echo First time: copying the already-built libraries from the Belobug build to save time...
  robocopy "D:\Games\VIctory-belobug\target\diag" "%REPO%\target\diag" /e /nfl /ndl /njh /njs /np >nul
)
cd /d "%REPO%"
echo Building (first time 10-20 minutes, then a few). Errors go to %BLOG%
cargo build --locked --profile diag -p victory --features diagnostics > "%BLOG%" 2>&1 || (echo BUILD FAILED - tell Claude & type "%BLOG%" | more & pause & exit /b 1)
echo BUILD OK>> "%BLOG%"
rem Paths in a victory.toml beside the build too, so the warm cache and your save are used even if
rem the settings below do not reach the game.
> victory.toml echo [paths]
>> victory.toml echo game_dir = '%GAME%'
>> victory.toml echo cache_dir = 'D:\Games\GTA6\belobug-cache'
>> victory.toml echo data_dir = 'D:\Games\GTA6\belobug-data'
>> victory.toml echo test_titles = []
rem Same shader/pipeline cache and saves as the Belobug build (warm cache = no compile stalls, keeps your save).
set "VICTORY_CACHE_DIR=D:\Games\GTA6\belobug-cache"
set "VICTORY_DATA_DIR=D:\Games\GTA6\belobug-data"
rem Black textures on NVIDIA: the 4080 takes 1,000,000 views at most and the engine kept 262,144 of them for itself,
rem so the game's textures past slot 737,855 read as black. Keep 65,536 instead: the game gets slots up to 934,463
rem (with 131,072 it used every slot up to that edge too).
rem (65,536 left body parts black: draws ran out of the engine's own slots. 131,072 is the balance.)
set "VICTORY_CAPPED_DYNAMIC_SLOTS=131072"
rem Lag: the game waited 140-175 ms a frame at present for the previous frame to be sent, while our
rem submit thread sat idle 61% of the time. Let the game prepare the next frame meanwhile (2 frames, was 1).
rem (2 made frames flicker back and forth between two images: back to 1.)
set "VICTORY_SUBMIT_FRAMES=1"
rem From codec-d/feloxy run I (RTX 3060: 2.5 -> 10-11 fps in the world, clean faces):
rem - buffer copies on the card instead of in PC memory (ours capped them at 2,048 MB on a 16 GB card; the
rem   card then reads them over PCIe every frame), with texture copies capped so both fit;
rem - NaN scrub: a NaN or infinity a shader writes becomes 0 instead of spreading into black blobs and squares
rem   through blur and the upscaler (part of the shader cache key: the first run translates shaders again).
set "VICTORY_CARD_BUFFERS_MB=4096"
set "VICTORY_TEXTURE_BUDGET_MB=7000"
set "VICTORY_NAN_SCRUB=1"
rem The fork's own play.ps1 settings (fast path), without AMD-only FSR 4 and ray tracing.
rem Black faces: wait for a texture's data instead of showing its old/empty image.
set "VICTORY_TEXTURE_NO_WAIT=0"
set "VICTORY_RELAY=2"
set "VICTORY_WIDE_BACK=1"
set "VICTORY_CARD_REHASH_RUNS=1"
set "VICTORY_JOIN_COPIES=1"
set "VICTORY_INDIRECT_WINDOW=1"
set "VICTORY_RELAY_COPY=1"
set "VICTORY_CARD_STEPS=2"
set "VICTORY_INDIRECT_BATCH=2"
set "VICTORY_MAP_THREADS=1"
set "VICTORY_TITLE_PRIORITIES=0"
set "VICTORY_CARD_AWAKE=1"
set "VICTORY_SHOW_AFTER=1"
set "VICTORY_AMBIENT=0.8"
set "VICTORY_D3D12_DRED=light"
set "VICTORY_THIN=1"
set "VICTORY_JOIN_PARTS=8"
set "VICTORY_UPLOAD_AHEAD=1"
rem Record every pipeline (for the warm-up launcher), and wait longer for one being made
rem instead of dropping its draws, which is what left the world black on the first run.
set "VICTORY_PIPELINE_BOOK=1"
rem (Cache is warm now: wait at most 0.5 s for a new pipeline, so a new one is a short hitch, not a 3 s freeze.)
set "VICTORY_PIPELINE_WAIT_MS=500"
rem The fork's renderer patches (measured faster by its author; off by default upstream).
set "VICTORY_PORT_CONSTANTS=1"
set "VICTORY_PORT_DESCRIPTORS=1"
set "VICTORY_PORT_CBV=1"
set "VICTORY_PORT_GUARD=1"
set "VICTORY_PORT_JOURNAL=1"
rem cool_fox's settings for 32 GB RAM and RTX cards.
set "VICTORY_LEVELS_ON_DEMAND=0"
set "VICTORY_CARD_BUFFERS_MIN_KB=64"
set "VICTORY_AMBIENT_AIR=1.5"
rem Memory budgets for a 32 GB PC (from cool_fox): less prefetch and idle staging when RAM is short,
rem fewer kept snapshots.
set "VICTORY_RESIDENCY=1"
set "VICTORY_RESIDENCY_LIMITED=1"
set "VICTORY_KEEP_SNAPSHOTS_MB=64"
rem Performance overlay: FPS, frame-time graph, GPU/VRAM/RAM and CPU cores. F3 shows/hides it.
set "VICTORY_PANEL=1"
rem Release build: none of the diagnostics counters and per-second reports that cost CPU on every draw.
echo Building the pipelines recorded by earlier sessions before the game starts (faster loading, fewer stutters)...
target\diag\victory.exe config > "%LOG%" 2>&1
rem A copy of the build's symbols for Claude to name the slow functions (the build's own files are hard links).
if not exist "D:\Games\GTA6\sym-ours" mkdir "D:\Games\GTA6\sym-ours"
copy /y "target\diag\victory.pdb" "D:\Games\GTA6\sym-ours\victory.pdb" >nul
copy /y "target\diag\victory.exe" "D:\Games\GTA6\sym-ours\victory.exe" >nul
rem Sample the busiest threads every 5 ms from 3 to 5 minutes in: where the frame time goes.
set "VICTORY_PROFILE=180,300,5,D:\Games\GTA6\profile_stacks.txt"
echo Starting GTA 6 (fast build)... log: %LOG%
target\diag\victory.exe run "%GAME%\game_scarlett_master.exe" --execute --console series-s >> "%LOG%" 2>&1
echo Game exited with code %ERRORLEVEL%.
timeout /t 5 >nul
