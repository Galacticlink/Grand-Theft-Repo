@echo off
title GTA 6 - Julio's build (Series X, DLSS, frame generation; F1 = Julio Menu)
setlocal
rem Colours: Windows Terminal and the console of Windows 10 and later understand these escape sequences.
for /f %%e in ('echo prompt $E^| cmd') do set "E=%%e"
set "C1=%E%[96m" & set "C2=%E%[92m" & set "C3=%E%[93m" & set "C4=%E%[95m" & set "C5=%E%[91m" & set "C0=%E%[0m"
set "REPO=D:\Games\VIctory-fox"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "LOG=D:\Games\GTA6\game_log.txt"
set "BLOG=D:\Games\GTA6\build_log.txt"
taskkill /f /im victory.exe >nul 2>&1
taskkill /f /im victory_sm.exe >nul 2>&1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%REPO%" mkdir "%REPO%"
echo %C1%Getting the newest version from GitHub (Galacticlink/Grand-Theft-Repo, foxhound)...%C0%
pushd "%REPO%"
if not exist ".git" (
  git init -q -b foxhound
  git remote add origin https://github.com/Galacticlink/Grand-Theft-Repo.git
)
git fetch -q origin foxhound && git reset -q --hard origin/foxhound || (echo %C5%DOWNLOAD FAILED - tell Claude%C0% & popd & (if not defined NOPAUSE pause) & exit /b 1)
git log -1 --format="  %C4%%%h%C0% %%s"
copy /y "launchers\Play GTA 6.cmd" "D:\Games\GTA6\Play GTA 6.bat" >nul
popd
cd /d "%REPO%"
if not exist "%REPO%\nvidia-sdk\Streamline\bin\x64\sl.interposer.dll" (
  echo %C1%Getting NVIDIA's DLSS and frame generation files ^(about 70 MB, from NVIDIA's own GitHub^)...%C0%
  powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\get-nvidia-sdks.ps1"
)
> victory.toml echo [paths]
>> victory.toml echo game_dir = '%GAME%'
>> victory.toml echo cache_dir = 'D:\Games\GTA6\fox-cache'
>> victory.toml echo data_dir = 'D:\Games\GTA6\belobug-data'
>> victory.toml echo test_titles = []
if not exist "%REPO%\victory-settings.txt" (
  > "%REPO%\victory-settings.txt" echo # Saved by the F1 menu; applied over the play settings at every start.
  >> "%REPO%\victory-settings.txt" echo VICTORY_PANEL=1
)
rem The optimized build for this PC's processor (fat LTO, -Ctarget-cpu=native, target\fast): when
rem fast_build.txt exists, or, in a bench run, when its line has JULIO_FAST_BUILD=1.
set "TGT=release"
if exist "D:\Games\GTA6\fast_build.txt" set "TGT=fast"
if /i "%~1"=="bench" if exist "D:\Games\GTA6\bench_switches.txt" (
  set "TGT=release"
  findstr /c:"JULIO_FAST_BUILD=1" "D:\Games\GTA6\bench_switches.txt" >nul && set "TGT=fast"
)
echo %C1%Building the newest version%C0% (only what changed; the first time several minutes). Log: %BLOG%
if "%TGT%"=="fast" (
  echo %C3%Optimized build for this processor: after an update this takes 10-20 minutes.%C0%
  set "RUSTFLAGS=-Ctarget-cpu=native"
  cargo build --profile fast --locked -p victory > "%BLOG%" 2>&1 || (echo %C5%BUILD FAILED - tell Claude%C0% & (if not defined NOPAUSE pause) & exit /b 1)
  set "RUSTFLAGS="
) else (
  cargo build --release --locked -p victory > "%BLOG%" 2>&1 || (echo %C5%BUILD FAILED - tell Claude%C0% & (if not defined NOPAUSE pause) & exit /b 1)
)
if /i "%~1"=="bench" (
  set "JULIO_BENCH=1"
  set "LOG=D:\Games\GTA6\bench_log.txt"
  echo %C3%BENCH RUN: the game is started, taken into the save by scripted presses of A, and closed after 13 minutes. Please do not use the PC meanwhile.%C0%
  start "bench timer" /min cmd /c "timeout /t 780 /nobreak >nul & taskkill /f /im victory.exe >nul 2>&1"
  if exist "D:\Games\GTA6\bench_profile.txt" set "JULIO_PROFILE=350,470,5,D:\Games\GTA6\profile_stacks.txt"
  if not exist "D:\Games\GTA6\sym-fox" mkdir "D:\Games\GTA6\sym-fox"
)
if /i "%~1"=="profile" (
  set "JULIO_PROFILE=150,210,4,D:\Games\GTA6\profile_stacks.txt"
  if not exist "D:\Games\GTA6\sym-fox" mkdir "D:\Games\GTA6\sym-fox"
  echo %C3%PROFILE RUN: play normally ^(drive around^) from about 2.5 minutes after the window opens until 3.5 minutes, then close the game.%C0%
)
if defined JULIO_PROFILE (
  copy /y "%REPO%\target\%TGT%\victory.pdb" "D:\Games\GTA6\sym-fox\" >nul
  copy /y "%REPO%\target\%TGT%\victory.exe" "D:\Games\GTA6\sym-fox\" >nul
)
echo %C1%Making the shader pipelines%C0% the game used before, ahead of playing (fewer hitches, things load right;
echo only new ones are made, so after the first time this is quick)...
set "VICTORY_HOST_WAVE=32"
"%REPO%\target\%TGT%\victory.exe" warm --used > "D:\Games\GTA6\warm_log.txt" 2>&1
set "VICTORY_HOST_WAVE="
echo.
rem The hardware scan: the first time (or when the hardware changed) what this PC has and what is picked for it.
powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\hardware-scan.ps1"
set "AFF=FFFFFFFF"
for /f "tokens=2 delims==" %%a in ('findstr /b "AFFINITY=" "%REPO%\hardware.txt" 2^>nul') do set "AFF=%%a"
echo %C2%In the game:%C0% %C3%F1%C0% = Julio Menu, %C3%F3%C0% = stats. First start converts shaders (slow until done).
echo %C2%Starting the game%C0% on all the processor's threads. Log: %LOG%
if defined JULIO_BENCH if exist "D:\Games\GTA6\bench_affinity.txt" set /p AFF=<"D:\Games\GTA6\bench_affinity.txt"
start "" /b /wait /abovenormal /affinity %AFF% powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\play-nvidia.ps1" -Exe "%GAME%\game_scarlett_master.exe" -Build %TGT% > "%LOG%" 2>&1
echo %C4%Game exited with code %ERRORLEVEL%.%C0%
timeout /t 5 >nul
