@echo off
title GTA 6 - Julio's build (DLSS + frame generation, F1 = settings)
setlocal
set "REPO=D:\Games\VIctory-julio"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "LOG=D:\Games\GTA6\game_log.txt"
taskkill /f /im victory.exe >nul 2>&1
taskkill /f /im victory_sm.exe >nul 2>&1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%REPO%" mkdir "%REPO%"
echo Getting the newest version from GitHub ^(Galacticlink/gta6-victor, dlss^)...
pushd "%REPO%"
if not exist ".git" (
  git init -q -b dlss
  git remote add origin https://github.com/Galacticlink/gta6-victor.git
)
git fetch -q origin dlss && git reset -q --hard origin/dlss || (echo DOWNLOAD FAILED - tell Claude & popd & pause & exit /b 1)
copy /y "launchers\*.bat" "D:\Games\GTA6\" >nul
popd
rem NVIDIA's DLSS files: taken from the earlier DLSS build's folder when it has them, else fetched.
if not exist "%REPO%\nvidia-sdk" if exist "D:\Games\VIctory-dlss\nvidia-sdk" robocopy "D:\Games\VIctory-dlss\nvidia-sdk" "%REPO%\nvidia-sdk" /e /njh /njs /nfl /ndl >nul
cd /d "%REPO%"
git log -1 --format="  %%h %%s"
if not exist "%REPO%\nvidia-sdk\DLSS\lib\Windows_x86_64\rel\nvngx_dlss.dll" (
  echo Getting NVIDIA's DLSS and Frame Generation files ^(about 70 MB, from NVIDIA's own GitHub^)...
  powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\get-nvidia-sdks.ps1"
)
rem NGX (DLSS) looks for its features in the folder of whoever starts it first; with frame generation that is
rem Streamline's, so DLSS super resolution was "not available" and the picture was only stretched (11/27).
if exist "%REPO%\nvidia-sdk\Streamline\bin\x64" copy /y "%REPO%\nvidia-sdk\DLSS\lib\Windows_x86_64\rel\nvngx_dlss.dll" "%REPO%\nvidia-sdk\Streamline\bin\x64\" >nul 2>&1
> victory.toml echo [paths]
>> victory.toml echo game_dir = '%GAME%'
>> victory.toml echo cache_dir = 'D:\Games\GTA6\dlss-cache'
>> victory.toml echo data_dir = 'D:\Games\GTA6\belobug-data'
>> victory.toml echo test_titles = []
echo Building the newest version (only what changed; the first time several minutes)...
powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\build-nvidia.ps1" > "D:\Games\GTA6\build_log.txt" 2>&1
if errorlevel 1 (echo BUILD FAILED - tell Claude. Log: D:\Games\GTA6\build_log.txt & pause & exit /b 1)
findstr /c:"Built:" "D:\Games\GTA6\build_log.txt" >nul || (echo BUILD FAILED - tell Claude. Log: D:\Games\GTA6\build_log.txt & pause & exit /b 1)
echo.
echo First start builds the layer (several minutes) and its shaders. In the game: F1 = settings
echo (DLSS, frame generation 2x, frame rate cap, resolution), F3 = numbers panel.
echo Kept on the fast P-cores. Log: %LOG%
start "" /b /wait /abovenormal /affinity FFFF powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\play-nvidia.ps1" -Exe "%GAME%\game_scarlett_master.exe" > "%LOG%" 2>&1
echo Game exited with code %ERRORLEVEL%.
timeout /t 5 >nul
