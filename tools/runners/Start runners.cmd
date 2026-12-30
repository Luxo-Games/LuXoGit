@echo off
setlocal
cd /d "%~dp0" || exit /b 1
for %%P in (Linux Windows) do start "LuXoGit %%P" "%~dp0pwsh\pwsh.exe" -NoLogo -NoProfile -NoExit -File "%~dp0runners\Start-Runner.ps1" -Platform %%P -DataRoot "%~dp0."
