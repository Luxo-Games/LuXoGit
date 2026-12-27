@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "NoDefaultCurrentDirectoryInExePath=1"
pushd "%SystemRoot%\System32" || exit /b 1
set "mode="
set "accounts=no"
set "result=0"
set "wait=no"
if "%~1"=="" set "wait=yes"
:options
if "%~1"=="" goto check
if /i "%~1"=="--check" goto mode
if /i "%~1"=="--install" goto mode
if /i "%~1"=="--accounts" (
    set "accounts=yes"
    goto next
)
:usage
echo Usage: setup.cmd [--check ^| --install] [--accounts]
echo Add --accounts for optional Settings ^> Accounts sign-in.
if /i not "%~1"=="--help" set "result=2"
goto done
:mode
if defined mode if /i not "%mode%"=="%~1" goto usage
set "mode=%~1"
:next
shift
goto options

:check
if /i "%PROCESSOR_ARCHITECTURE%"=="AMD64" goto git
if /i "%PROCESSOR_ARCHITEW6432%"=="AMD64" goto git
echo This build targets Windows x64.
set "result=1"
goto done

:git
git.exe --no-lazy-fetch --version 2>nul
if not errorlevel 1 goto optional
set "result=1"
echo LuXoGit needs Git 2.45 or newer on PATH.
echo Install Git for Windows from https://git-scm.com/install/windows
echo Select Git from the command line and third-party software.
set "action=install"
git.exe --version >nul 2>nul
if not errorlevel 1 set "action=upgrade"
where.exe winget.exe >nul 2>nul
if errorlevel 1 goto done
echo Proposed command: winget %action% --id Git.Git --exact --source winget --interactive
if /i not "%mode%"=="--install" (
    echo Run .\setup.cmd --install to review and start the installer.
    goto done
)
choice.exe /C YN /M "Run this command now"
if errorlevel 2 goto done
if not errorlevel 1 goto done
winget.exe %action% --id Git.Git --exact --source winget --interactive
if errorlevel 1 goto done
echo Restart LuXoGit and recheck from a new terminal so PATH is up to date.
set "result=0"
goto done

:optional
if "%accounts%"=="no" (
    echo Regular Fetch can use Git's saved credentials. Optional account checks use --accounts.
    goto ready
)
echo Checking optional account sign-in
git.exe credential-manager --version 2>nul
if errorlevel 1 (
    echo Rerun the Git for Windows installer and select Git Credential Manager for sign-in.
    set "result=1"
)
curl.exe --disable --version 2>nul | findstr.exe /i /c:"https" >nul
if errorlevel 1 (
    echo Account verification needs curl.exe with HTTPS on PATH.
    set "result=1"
)

:ready
if "%result%"=="0" echo Run LuXoGit.exe to open the sample with Ctrl+O.
:done
popd
if "%wait%"=="yes" pause
exit /b %result%
