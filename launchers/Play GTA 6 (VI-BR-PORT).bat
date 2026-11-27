@echo off
title GTA 6 - VI-BR-PORT fork (edsuuu, NVIDIA 32-lane build) - comparison
setlocal
set "REPO=D:\Games\VIctory-vibr"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "LOG=D:\Games\GTA6\vibr_log.txt"
set "BLOG=D:\Games\GTA6\vibr_build_log.txt"
taskkill /f /im victory.exe >nul 2>&1
taskkill /f /im victory_sm.exe >nul 2>&1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%REPO%\.git" (
  echo Downloading VI-BR-PORT from GitHub ^(edsuuu/VI-BR-PORT^)...
  git clone -q https://github.com/edsuuu/VI-BR-PORT.git "%REPO%" || (echo DOWNLOAD FAILED - tell Claude & pause & exit /b 1)
) else (
  echo Updating VI-BR-PORT...
  pushd "%REPO%" & git fetch -q origin main & git reset -q --hard origin/main & popd
)
cd /d "%REPO%"
git log -1 --format="  %%h %%s"
> victory.toml echo [paths]
>> victory.toml echo game_dir = '%GAME%'
>> victory.toml echo cache_dir = 'D:\Games\GTA6\vibr-cache'
>> victory.toml echo data_dir = 'D:\Games\GTA6\belobug-data'
>> victory.toml echo test_titles = []
echo Building (first time: several minutes). Log: %BLOG%
cargo build --locked --release -p victory > "%BLOG%" 2>&1 || (echo BUILD FAILED - tell Claude & pause & exit /b 1)
echo BUILD OK>> "%BLOG%"
rem The fork's own measured settings (its README), Series S, 1080p window.
for /f "tokens=1 delims==" %%v in ('set VICTORY_ 2^>nul') do set "%%v="
set VICTORY_RT_MISS=1
set VICTORY_RELAY=2
set VICTORY_CARD_STEPS=2
set VICTORY_THIN=0
set VICTORY_DISPLAY_MODE=1920x1080
set VICTORY_PIPELINE_BOOK=1
set VICTORY_MEMORY_CARD_MB=1024
set VICTORY_UPSCALER=6
set VICTORY_AMBIENT=constant:0.1
set VICTORY_AMBIENT_AIR=0.8
set VICTORY_CARD_BUFFERS_MIN_KB=64
set VICTORY_PORT_CONSTANTS=1
set VICTORY_SHOW_AFTER=1
set VICTORY_D3D12_DRED=light
echo First start translates every shader again (its own cache): slow until it has them.
echo Starting VI-BR-PORT on the fast P-cores. Log: %LOG%
start "" /b /wait /abovenormal /affinity FFFF "%REPO%\target\release\victory.exe" run "%GAME%\game_scarlett_master.exe" --console series-s --execute > "%LOG%" 2>&1
echo Game exited with code %ERRORLEVEL%.
timeout /t 5 >nul
