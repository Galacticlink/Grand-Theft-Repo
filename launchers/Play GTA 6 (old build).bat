@echo off
title GTA 6 - Julio's build (NVIDIA Megafork + our fixes)
setlocal
set "REPO=D:\Games\VIctory-megafork"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "LOG=D:\Games\GTA6\game_log.txt"
set "BLOG=D:\Games\GTA6\build_log.txt"
taskkill /f /im victory.exe >nul 2>&1
taskkill /f /im victory_sm.exe >nul 2>&1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%REPO%" mkdir "%REPO%"
where git >nul 2>&1 && (
  echo Getting the newest version from GitHub ^(Galacticlink/gta6-victor^)...
  pushd "%REPO%"
  if not exist ".git" (
    git init -q -b megafork
    git remote add origin https://github.com/Galacticlink/gta6-victor.git
  )
  git fetch -q origin megafork && git reset -q --hard origin/megafork && echo Up to date: & git log -1 --format="  %%h %%s"
  copy /y "launchers\*.bat" "D:\Games\GTA6\" >nul
  popd
) || (
  echo Git not found: unpacking megafork-src.zip instead...
  tar -xf "D:\Games\GTA6\megafork-src.zip" -C "D:\Games" || (echo UNPACK FAILED & pause & exit /b 1)
)
cd /d "%REPO%"
> victory.toml echo [paths]
>> victory.toml echo game_dir = '%GAME%'
>> victory.toml echo cache_dir = 'D:\Games\GTA6\megafork-cache'
>> victory.toml echo data_dir = 'D:\Games\GTA6\belobug-data'
>> victory.toml echo test_titles = []
echo Building (a few minutes after an update). Log: %BLOG%
cargo build --locked --profile diag -p victory --features diagnostics > "%BLOG%" 2>&1 || (echo BUILD FAILED - tell Claude & pause & exit /b 1)
echo BUILD OK>> "%BLOG%"
rem 720p instead of the fork's 540p: the 4080 sat about 60%% idle at 540p, and half scale made the game's own
rem upscaler ghost (double images, crawling pixels around heads when moving).
rem The 13900KF's 8 fast P-cores only (16 threads): median 11.2 -> 12.7 fps, up to 18 in Julio's runs.
echo Starting (Series S, 720p + the game's own upscaler, NVIDIA settings). Log: %LOG%
echo Close the game with the window's X so the pipelines it built are saved.
choice /c PS /t 4 /d P /n /m "Starting in 4 seconds. Press S for settings (resolution, brightness, mode)... "
if errorlevel 2 call "D:\Games\GTA6\GTA 6 Settings (old build).bat"
set RES=720& set LIGHT=0.8& set MODE=normal& set ASYNC=1
if exist "D:\Games\GTA6\settings.txt" for /f "usebackq tokens=1,2 delims==" %%a in ("D:\Games\GTA6\settings.txt") do set "%%a=%%b"
set "EXTRA="
if /i "%MODE%"=="quality" set "EXTRA=-Quality"
if "%ASYNC%"=="1" set "EXTRA=%EXTRA% -AsyncSubmit"
echo Settings: %RES%p, shade %LIGHT%, %MODE% mode, async %ASYNC%  (change them with GTA 6 Settings (old build).bat)
start "" /b /wait /abovenormal /affinity FFFF powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\play-nvidia.ps1" -Exe "%GAME%\game_scarlett_master.exe" -Resolution %RES% -Ambient "%LIGHT%" %EXTRA% > "%LOG%" 2>&1
echo Game exited with code %ERRORLEVEL%.
timeout /t 5 >nul
