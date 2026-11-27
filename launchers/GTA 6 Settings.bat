@echo off
title GTA 6 - Settings
setlocal enabledelayedexpansion
set "CFG=D:\Games\GTA6\settings.txt"
set RES=720& set LIGHT=0.8& set MODE=normal& set ASYNC=1
if exist "%CFG%" for /f "usebackq tokens=1,2 delims==" %%a in ("%CFG%") do set "%%a=%%b"
:menu
cls
echo ============== GTA 6 SETTINGS ==============
echo.
echo  1. Resolution .......... !RES!p
echo  2. Brightness of shade . !LIGHT!
echo  3. Mode ................ !MODE!
echo  4. Faster submitting ... !ASYNC!  (1 = on)
echo.
echo  S. Save and close        Q. Close without saving
echo ============================================
choice /c 1234SQ /n /m "Pick: "
if errorlevel 6 exit /b
if errorlevel 5 goto save
if errorlevel 4 goto async
if errorlevel 3 goto mode
if errorlevel 2 goto light
goto res
:res
echo.
echo Resolution the game renders at (then upscaled to 1080p). Lower = sharper fps, blurrier.
echo   1 = 1080p (sharpest, slowest)   2 = 720p (default)   3 = 540p   4 = 480p (fastest)
choice /c 1234 /n /m "Pick: "
if errorlevel 4 (set RES=480) else if errorlevel 3 (set RES=540) else if errorlevel 2 (set RES=720) else set RES=1080
goto menu
:light
echo.
echo How bright shaded areas are (no ray tracing on NVIDIA, so it is estimated):
echo   1 = Normal (0.8, default)   2 = Brighter (1.0)   3 = Darker (0.6)   4 = Flat dark (VI-BR-PORT style)
choice /c 1234 /n /m "Pick: "
if errorlevel 4 (set LIGHT=constant:0.1) else if errorlevel 3 (set LIGHT=0.6) else if errorlevel 2 (set LIGHT=1.0) else set LIGHT=0.8
goto menu
:mode
echo.
echo   1 = normal (more fps)   2 = quality (fewer flashes/jumping bodies, about 7 fps less)
choice /c 12 /n /m "Pick: "
if errorlevel 2 (set MODE=quality) else set MODE=normal
goto menu
:async
if "!ASYNC!"=="1" (set ASYNC=0) else set ASYNC=1
goto menu
:save
> "%CFG%" echo RES=!RES!
>> "%CFG%" echo LIGHT=!LIGHT!
>> "%CFG%" echo MODE=!MODE!
>> "%CFG%" echo ASYNC=!ASYNC!
echo Saved. Start Play GTA 6.bat.
timeout /t 3 >nul
