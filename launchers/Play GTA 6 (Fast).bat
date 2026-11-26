@echo off
title GTA 6 - Fast (release build, no diagnostics)
setlocal
set "REPO=D:\Games\VIctory-belobug"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "LOG=D:\Games\GTA6\fast_log.txt"
taskkill /f /im victory.exe >nul 2>&1
cd /d "%REPO%"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
echo Building the fast release build (the first time takes 10-20 minutes)...
cargo build --locked --release -p victory || (echo BUILD FAILED & pause & exit /b 1)
if not exist target\release\victory.exe (echo Run "Setup GTA 6 (Belobug fork).bat" first. & pause & exit /b 1)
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
set "VICTORY_PIPELINE_WAIT_MS=3000"
rem The fork's renderer patches (measured faster by its author; off by default upstream).
set "VICTORY_PORT_CONSTANTS=1"
set "VICTORY_PORT_DESCRIPTORS=1"
set "VICTORY_PORT_CBV=1"
set "VICTORY_PORT_GUARD=1"
set "VICTORY_PORT_JOURNAL=1"
rem cool_fox's settings for 32 GB RAM and RTX cards.
set "VICTORY_LEVELS_ON_DEMAND=1"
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
echo Starting GTA 6 (fast build)... log: %LOG%
target\release\victory.exe run "%GAME%\game_scarlett_master.exe" --execute --console series-s > "%LOG%" 2>&1
echo Game exited with code %ERRORLEVEL%.
timeout /t 5 >nul
