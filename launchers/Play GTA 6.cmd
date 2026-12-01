@echo off
title GTA 6 - Julio's build (GTRepo on trustno1's VIctory-NVIDIA) - F1 settings, F2 mod menu, F3 stats
setlocal
rem Julio's launcher for his build on trustno1's VIctory-NVIDIA (branch julio-tn of Galacticlink/Grand-Theft-Repo).
rem Every start: the newest version from GitHub, built for this PC, then the game with the engine's play
rem settings, the F1 menu's choices and Julio's extras. The engine makes its shaders ahead at the first start
rem of a new version by itself.
rem "Play GTA 6.bat bench": the bench loop's run (bench_switches.txt, scripted Enter presses, 13 minutes).
for /f %%e in ('echo prompt $E^| cmd') do set "E=%%e"
set "C1=%E%[96m" & set "C2=%E%[92m" & set "C3=%E%[93m" & set "C4=%E%[95m" & set "C5=%E%[91m" & set "C0=%E%[0m"
set "REPO=D:\Games\VIctory-julio"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "G=D:\Games\GTA6"
set "LOG=%G%\game_log.txt"
set "BLOG=%G%\build_log.txt"
taskkill /f /im whiplash-nvidia.exe >nul 2>&1
taskkill /f /im victory.exe >nul 2>&1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%REPO%" mkdir "%REPO%"
echo %C1%Getting the newest version from GitHub (Galacticlink/Grand-Theft-Repo, julio-tn)...%C0%
pushd "%REPO%"
if not exist ".git" (
  git init -q -b julio-tn
  git remote add origin https://github.com/Galacticlink/Grand-Theft-Repo.git
)
git fetch -q --depth 50 origin julio-tn && git reset -q --hard origin/julio-tn || (echo %C5%DOWNLOAD FAILED - tell Claude%C0% & popd & (if not defined NOPAUSE pause) & exit /b 1)
git log -1 --format="  %C4%%%h%C0% %%s"
popd

echo %C1%Building the newest version%C0% (only what changed; the first time and after big updates 10+ minutes). Log: %BLOG%
pushd "%REPO%"
cargo build --release --locked --bin victory > "%BLOG%" 2>&1 || (echo %C5%BUILD FAILED - tell Claude%C0% & popd & (if not defined NOPAUSE pause) & exit /b 1)
popd
set "EXE=%REPO%\target\release\victory.exe"

rem Where the engine keeps the F1 menu's settings and its logs, and Julio's saves.
set "VICTORY_HOME=%G%\julio-home"
rem Its own shader cache: the stock build's pipelines (tn-cache) are not this build's, and a cache
rem shared with it made the game compile them while playing (0.2 fps, then a lost device, 11/30).
set "VICTORY_CACHE_DIR=%G%\julio-cache"
set "VICTORY_DATA_DIR=%G%\belobug-data"
if not exist "%VICTORY_HOME%" mkdir "%VICTORY_HOME%"
rem The first start: the F1 menu's choices from the Whiplash build, and a copy of the saves kept aside.
if not exist "%VICTORY_HOME%\victory-settings.txt" if exist "%G%\whiplash-home\victory-settings.txt" copy /y "%G%\whiplash-home\victory-settings.txt" "%VICTORY_HOME%\victory-settings.txt" >nul
if not exist "%G%\belobug-data-backup" robocopy "%G%\belobug-data" "%G%\belobug-data-backup" /E /NFL /NDL /NJH /NJS >nul
rem NVIDIA's DLSS files, as the earlier build fetched them.
if exist "D:\Games\VIctory-fox\nvidia-sdk\Streamline\bin\x64\sl.interposer.dll" set "VICTORY_STREAMLINE_DIR=D:\Games\VIctory-fox\nvidia-sdk\Streamline\bin\x64"

rem Julio's extras, on top of the engine's play settings (the F1 menu's saved choices still go over them).
rem The water's own light (trustno1's build leaves it out on NVIDIA cards: dark water); Julio's build has the
rem fixes for the dark blocks it brought there. F1, page 3, WATER LIGHT: off.
set "MORE=--set VICTORY_LEILA_MENU=1 --set VICTORY_FAULT_UNLOCKED=1 --set VICTORY_WINDOW_MAXIMIZED=1 --set VICTORY_WATER_LIGHT=1"
if exist "%G%\victory-icon.ico" set "MORE=%MORE% --set VICTORY_WINDOW_ICON=%G%\victory-icon.ico"

if /i "%~1"=="bench" (
  set "LOG=%G%\bench_log.txt"
  set "MORE=%MORE% --set VICTORY_KEYS=10:Enter,15:Enter,20:Enter,25:Enter,30:Enter,35:Enter,40:Enter,45:Enter,50:Enter,55:Enter,60:Enter,65:Enter,70:Enter,75:Enter,80:Enter,85:Enter,90:Enter,95:Enter,100:Enter,105:Enter,110:Enter,115:Enter,120:Enter,125:Enter,130:Enter,135:Enter,140:Enter,145:Enter,150:Enter,155:Enter,160:Enter,165:Enter,170:Enter"
  if exist "%G%\bench_switches.txt" (
    for /f "usebackq tokens=* eol=#" %%s in ("%G%\bench_switches.txt") do call set "MORE=%%MORE%% --set %%s"
  )
  echo %C3%BENCH RUN: the game is started, taken into the save by scripted presses of Enter, and closed after 13 minutes. Please do not use the PC meanwhile.%C0%
  start "bench timer" /min cmd /c "timeout /t 780 /nobreak >nul & taskkill /f /im victory.exe >nul 2>&1"
)

echo %C2%In the game:%C0% %C3%F1%C0% = settings, %C3%F2%C0% = mod menu, %C3%F3%C0% = stats.
echo %C2%Starting the game.%C0% Log: %LOG%
if /i "%~1"=="bench" (
  start "" /b /wait /abovenormal "%EXE%" play "%GAME%\game_scarlett_master.exe" %MORE% < nul > "%LOG%" 2>&1
) else (
  start "" /b /wait /abovenormal "%EXE%" play "%GAME%\game_scarlett_master.exe" %MORE% > "%LOG%" 2>&1
)
echo %C4%Game exited with code %ERRORLEVEL%.%C0%
timeout /t 5 >nul
rem The launcher itself from the newest version, put in place last (a running .bat is read as it goes).
copy /y "%REPO%\launchers\Play GTA 6.cmd" "%G%\Play GTA 6.bat" >nul & exit /b 0
