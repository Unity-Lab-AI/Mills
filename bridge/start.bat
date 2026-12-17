@echo off
rem LEGACY SHIM (T-455): the hub's launcher is the native "vr-run start" now (vr-run stop / status / autostart too).
rem This file stays for what already calls it (the old Startup launcher, bridge\restart.js --hard, shortcuts): it hands
rem over to vr-run.exe when this checkout has it built, else it runs the frozen launcher below, as before.
if exist "%~dp0..\native\dist\x86_64-pc-windows-gnu\vr-run.exe" ("%~dp0..\native\dist\x86_64-pc-windows-gnu\vr-run.exe" start --root "%~dp0." %* & pause & exit /b)
cd /d "%~dp0"
rem Starts the VibeRoller hub: one window serves every account. To start it by itself at sign-in, run autostart-windows.cmd once.
title VibeRoller (leave this window open)
where node >nul 2>nul || (echo Node.js is required: https://nodejs.org & pause & exit /b 1)
where claude >nul 2>nul || (echo Claude Code is required. & pause & exit /b 1)
if not exist "auth.json" (
  echo First run: type the VibeRoller password for the "mills" account.
  set /p MILLS_PW=Password:
  call node set-password.js "%%MILLS_PW%%" || (pause & exit /b 1)
)
rem run.js = supervisor: owns the tunnel, runs server.js under it and restarts it when asked
rem (node restart.js) or when it crashes. Closing this window stops everything.
node run.js
pause
