@echo off
title GTA 6 - DLSS + Frame Generation build (pepezin-ai/VIctory-NVIDIA) - F1 in game = settings
setlocal
set "REPO=D:\Games\VIctory-dlss"
set "GAME=D:\Games\GTA6\Julios GTA6 Dump from Xbox"
set "LOG=D:\Games\GTA6\dlss_log.txt"
taskkill /f /im victory.exe >nul 2>&1
taskkill /f /im victory_sm.exe >nul 2>&1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not exist "%REPO%\.git" (
  echo Downloading the DLSS build from GitHub ^(pepezin-ai/VIctory-NVIDIA^)...
  git clone -q https://github.com/pepezin-ai/VIctory-NVIDIA.git "%REPO%" || (echo DOWNLOAD FAILED - tell Claude & pause & exit /b 1)
) else (
  echo Updating the DLSS build...
  pushd "%REPO%" & git fetch -q origin main & git reset -q --hard origin/main & popd
)
cd /d "%REPO%"
git log -1 --format="  %%h %%s"
if not exist "%REPO%\nvidia-sdk\DLSS\lib\Windows_x86_64\rel\nvngx_dlss.dll" (
  echo Getting NVIDIA's DLSS and Frame Generation files ^(about 70 MB, from NVIDIA's own GitHub^)...
  powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\get-nvidia-sdks.ps1"
)
> victory.toml echo [paths]
>> victory.toml echo game_dir = '%GAME%'
>> victory.toml echo cache_dir = 'D:\Games\GTA6\dlss-cache'
>> victory.toml echo data_dir = 'D:\Games\GTA6\belobug-data'
>> victory.toml echo test_titles = []
echo.
echo First start builds the layer (several minutes) and its shaders. In the game: F1 = settings
echo (DLSS, frame generation 2x, frame rate cap, resolution), F3 = numbers panel.
echo Kept on the fast P-cores. Log: %LOG%
start "" /b /wait /abovenormal /affinity FFFF powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\play-nvidia.ps1" -Exe "%GAME%\game_scarlett_master.exe" > "%LOG%" 2>&1
echo Game exited with code %ERRORLEVEL%.
timeout /t 5 >nul
