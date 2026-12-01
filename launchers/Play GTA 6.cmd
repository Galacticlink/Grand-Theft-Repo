@echo off
title GTA 6 - Julio's build on Whiplash (F1 = settings, F2 = mod menu, F3 = stats)
setlocal
rem Julio's launcher for his build on the Whiplash engine (branch julio-wl of Galacticlink/Grand-Theft-Repo).
rem Every start: the newest version from GitHub, built for this PC, the shader pipelines made ahead with a
rem colour bar, then the game with Whiplash's play settings, the F1 menu's choices and Julio's extras.
rem "Play GTA 6.bat bench": the bench loop's run (bench_switches.txt, scripted Enter presses, 13 minutes).
for /f %%e in ('echo prompt $E^| cmd') do set "E=%%e"
set "C1=%E%[96m" & set "C2=%E%[92m" & set "C3=%E%[93m" & set "C4=%E%[95m" & set "C5=%E%[91m" & set "C0=%E%[0m"
set "REPO=D:\Games\Whiplash-julio"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "LOG=D:\Games\GTA6\game_log.txt"
set "BLOG=D:\Games\GTA6\build_log.txt"
taskkill /f /im whiplash-nvidia.exe >nul 2>&1
taskkill /f /im victory.exe >nul 2>&1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%REPO%" mkdir "%REPO%"
echo %C1%Getting the newest version from GitHub (Galacticlink/Grand-Theft-Repo, julio-wl)...%C0%
pushd "%REPO%"
if not exist ".git" (
  git init -q -b julio-wl
  git remote add origin https://github.com/Galacticlink/Grand-Theft-Repo.git
)
git fetch -q origin julio-wl && git reset -q --hard origin/julio-wl || (echo %C5%DOWNLOAD FAILED - tell Claude%C0% & popd & (if not defined NOPAUSE pause) & exit /b 1)
git log -1 --format="  %C4%%%h%C0% %%s"
copy /y "launchers\Play GTA 6.cmd" "D:\Games\GTA6\Play GTA 6.bat" >nul
popd
cd /d "%REPO%"

rem Bench only: a run of trustno1's VIctory-NVIDIA (its newest main) instead of Whiplash, when the bench
rem switches hold the line BUILD=trustno1 (a side-by-side test; its own folders, a copy of the saves).
if /i "%~1"=="bench" findstr /x /c:"BUILD=trustno1" "D:\Games\GTA6\bench_switches.txt" >nul 2>&1 && goto :trustno1

rem Where Whiplash keeps its settings (the F1 menu's), logs and caches, and Julio's saves.
set "WHIPLASH_HOME=D:\Games\GTA6\whiplash-home"
set "WHIPLASH_CACHE_DIR=D:\Games\GTA6\whiplash-cache"
set "WHIPLASH_DATA_DIR=D:\Games\GTA6\belobug-data"
set "WHIPLASH_GAME_DIR=%GAME%"
rem NVIDIA's DLSS files, as the earlier build fetched them.
if exist "D:\Games\VIctory-fox\nvidia-sdk\Streamline\bin\x64\sl.interposer.dll" set "VICTORY_STREAMLINE_DIR=D:\Games\VIctory-fox\nvidia-sdk\Streamline\bin\x64"

echo %C1%Building the newest version%C0% (only what changed; after an update several minutes). Log: %BLOG%
cargo build --release --locked --bin whiplash-nvidia > "%BLOG%" 2>&1 || (echo %C5%BUILD FAILED - tell Claude%C0% & (if not defined NOPAUSE pause) & exit /b 1)
set "EXE=%REPO%\target\release\whiplash-nvidia.exe"

rem Julio's extras, on top of Whiplash's play settings (the F1 menu's saved choices still go over them).
set "MORE=--set VICTORY_LEILA_MENU=1 --set VICTORY_FAULT_UNLOCKED=1 --set VICTORY_WINDOW_MAXIMIZED=1"
if exist "D:\Games\GTA6\victory-icon.ico" set "MORE=%MORE% --set VICTORY_WINDOW_ICON=D:\Games\GTA6\victory-icon.ico"

if /i "%~1"=="bench" (
  set "LOG=D:\Games\GTA6\bench_log.txt"
  set "MORE=%MORE% --set VICTORY_KEYS=10:Enter,15:Enter,20:Enter,25:Enter,30:Enter,35:Enter,40:Enter,45:Enter,50:Enter,55:Enter,60:Enter,65:Enter,70:Enter,75:Enter,80:Enter,85:Enter,90:Enter,95:Enter,100:Enter,105:Enter,110:Enter,115:Enter,120:Enter,125:Enter,130:Enter,135:Enter,140:Enter,145:Enter,150:Enter,155:Enter,160:Enter,165:Enter,170:Enter"
  if exist "D:\Games\GTA6\bench_switches.txt" (
    for /f "usebackq tokens=* eol=#" %%s in ("D:\Games\GTA6\bench_switches.txt") do call set "MORE=%%MORE%% --set %%s"
  )
  echo %C3%BENCH RUN: the game is started, taken into the save by scripted presses of Enter, and closed after 13 minutes. Please do not use the PC meanwhile.%C0%
  start "bench timer" /min cmd /c "timeout /t 780 /nobreak >nul & taskkill /f /im whiplash-nvidia.exe >nul 2>&1"
)

echo %C1%Making the shader pipelines%C0% the game used before, ahead of playing (only new ones; quick after the first time)...
"%EXE%" warm --used > "D:\Games\GTA6\warm_log.txt"
echo.
rem The hardware scan: the first time (or when the hardware changed) what this PC has.
powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\hardware-scan.ps1"
set "AFF=FFFFFFFF"
for /f "tokens=2 delims==" %%a in ('findstr /b "AFFINITY=" "%REPO%\hardware.txt" 2^>nul') do set "AFF=%%a"
echo %C2%In the game:%C0% %C3%F1%C0% = settings, %C3%F2%C0% = mod menu, %C3%F3%C0% = stats.
echo %C2%Starting the game%C0% on all the processor's threads. Log: %LOG%
start "" /b /wait /abovenormal /affinity %AFF% "%EXE%" play "%GAME%" %MORE% > "%LOG%" 2>&1
echo %C4%Game exited with code %ERRORLEVEL%.%C0%
timeout /t 5 >nul
goto :eof

:trustno1
set "TREPO=D:\Games\VIctory-tn"
set "LOG=D:\Games\GTA6\bench_log.txt"
if not exist "%TREPO%" mkdir "%TREPO%"
echo %C1%Getting trustno1's newest VIctory-NVIDIA (for the side-by-side bench)...%C0%
pushd "%TREPO%"
if not exist ".git" (
  git init -q -b main
  git remote add origin https://github.com/trustno1-coder/VIctory-NVIDIA.git
)
git fetch -q --depth 1 origin main && git reset -q --hard origin/main || (echo %C5%DOWNLOAD FAILED%C0% & popd & exit /b 1)
git log -1 --format="  %C4%%%h%C0% %%s"
echo %C1%Building it%C0% (the first time 10+ minutes). Log: D:\Games\GTA6\tn_build_log.txt
cargo build --release --locked --bin victory > "D:\Games\GTA6\tn_build_log.txt" 2>&1 || (echo %C5%BUILD FAILED%C0% & popd & exit /b 1)
popd
set "TEXE=%TREPO%\target\release\victory.exe"
set "VICTORY_HOME=D:\Games\GTA6\tn-home"
set "VICTORY_CACHE_DIR=D:\Games\GTA6\tn-cache"
set "VICTORY_DATA_DIR=D:\Games\GTA6\tn-data"
if exist "D:\Games\VIctory-fox\nvidia-sdk\Streamline\bin\x64\sl.interposer.dll" set "VICTORY_STREAMLINE_DIR=D:\Games\VIctory-fox\nvidia-sdk\Streamline\bin\x64"
if not exist "D:\Games\GTA6\tn-home" mkdir "D:\Games\GTA6\tn-home"
rem A copy of Julio's saves, made once, so this build never writes to his own.
if not exist "D:\Games\GTA6\tn-data" robocopy "D:\Games\GTA6\belobug-data" "D:\Games\GTA6\tn-data" /E /NFL /NDL /NJH /NJS >nul
set "TMORE=--res 1080to1440 --dlss quality --framegen 2 --set VICTORY_DLSS_PRESET=k --set VICTORY_FAULT_UNLOCKED=1"
set "TMORE=%TMORE% --set VICTORY_KEYS=10:Enter,15:Enter,20:Enter,25:Enter,30:Enter,35:Enter,40:Enter,45:Enter,50:Enter,55:Enter,60:Enter,65:Enter,70:Enter,75:Enter,80:Enter,85:Enter,90:Enter,95:Enter,100:Enter,105:Enter,110:Enter,115:Enter,120:Enter,125:Enter,130:Enter,135:Enter,140:Enter,145:Enter,150:Enter,155:Enter,160:Enter,165:Enter,170:Enter"
echo %C3%BENCH RUN (trustno1's build): closed after 13 minutes. Please do not use the PC meanwhile.%C0%
start "bench timer" /min cmd /c "timeout /t 780 /nobreak >nul & taskkill /f /im victory.exe >nul 2>&1"
start "" /b /wait /abovenormal "%TEXE%" play "%GAME%\game_scarlett_master.exe" %TMORE% < nul > "%LOG%" 2>&1
echo %C4%Game exited with code %ERRORLEVEL%.%C0%
timeout /t 5 >nul
