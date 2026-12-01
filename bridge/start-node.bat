@echo off
cd /d "%~dp0"
rem LEGACY SHIM (T-455): the native AI host's "vr-host run" does this now (same folder, same ai-node.json, the same restart
rem rules). An install that still starts this file (an old Startup launcher, the JavaScript control app) gets the native
rem host when "vr-host install" put it in this folder; else the frozen JavaScript host below runs, as before.
if exist "%~dp0vr-host.exe" ("%~dp0vr-host.exe" run --config "%~dp0ai-node.json" & exit /b)
rem Starts this PC's VibeRoller AI node (bridge\ai-node.js): it lends Unity's local engines (Ollama, image, voice,
rem speech) and its AI to the hub named in bridge\ai-node.json, connecting out. A second copy waits for the first.
rem The knife (stop-viberoller-host) pauses it; the heart (start-viberoller-host) starts or resumes it.
rem Exit codes: 0 = stopped (closes this window); 2 = another copy runs in this folder: look again in 30 seconds (it may
rem be one that is ending, or a lock left by a power-off), like the native host's supervisor; 3 = new code or an update
rem arrived: start again at once; anything else = it crashed: start again after 10 seconds. Closing the window stops it.
title VibeRoller AI node (leave this window open)
where node >nul 2>nul || (echo Node.js is required: https://nodejs.org & pause & exit /b 1)
if not exist "ai-node.json" (echo bridge\ai-node.json is missing: copy ai-node.example.json to ai-node.json and fill in the hub, name and token. & pause & exit /b 1)
:run
node ai-node.js
if errorlevel 4 goto crashed
if errorlevel 3 goto run
if errorlevel 2 goto running
if errorlevel 1 goto crashed
exit /b 0
:running
echo Another AI node runs in this folder; looking again in 30 seconds (close this window to stop).
timeout /t 30 /nobreak >nul
goto run
:crashed
echo The AI node stopped with an error; starting it again in 10 seconds (close this window to stop it).
timeout /t 10 /nobreak >nul
goto run
