@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "NoDefaultCurrentDirectoryInExePath=1"
set "LUXOGIT_EXE=%~dp0LuXoGit.exe"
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
if /i "%~1"=="--shortcut" goto mode
if /i "%~1"=="--accounts" (
    set "accounts=yes"
    goto next
)
:usage
echo Usage: setup.cmd [--check ^| --install] [--accounts]
echo        setup.cmd --shortcut
echo Use --shortcut to add this copy to Windows Search and Start for your account.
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
if /i "%mode%"=="--shortcut" if "%accounts%"=="yes" goto usage
if /i "%PROCESSOR_ARCHITECTURE%"=="AMD64" goto supported
if /i "%PROCESSOR_ARCHITEW6432%"=="AMD64" goto supported
echo This build targets Windows x64.
set "result=1"
goto done

:supported
if /i "%mode%"=="--shortcut" goto shortcut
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
if not "%result%"=="0" goto done
echo Run LuXoGit.exe to open the sample with Ctrl+O.
if "%wait%"=="no" goto done
if not exist "%LUXOGIT_EXE%" goto done
choice.exe /C YN /M "Add this copy of LuXoGit to Windows Search and Start for your account"
if errorlevel 2 goto done
if not errorlevel 1 goto done

:shortcut
if not exist "%LUXOGIT_EXE%" (
    echo Extract the whole ZIP before adding LuXoGit to Start.
    set "result=1"
    goto done
)
rem Pass the package path as data, including any shell metacharacters.
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command ^
    "$ErrorActionPreference = 'Stop'; try {" ^
    "$exe = $env:LUXOGIT_EXE;" ^
    "if (![IO.File]::Exists($exe)) { throw 'Expected a LuXoGit.exe file.' }" ^
    "$path = Join-Path ([Environment]::GetFolderPath('Programs', 'Create')) 'LuXoGit.lnk';" ^
    "$existing = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue;" ^
    "if ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'The Start menu entry is a symbolic link.' }" ^
    "$shell = New-Object -ComObject WScript.Shell;" ^
    "$link = $shell.CreateShortcut($path);" ^
    "$description = 'LuXoGit - Git desktop client';" ^
    "if ($existing -and ($link.Description -ne $description -or $link.Arguments -or [IO.Path]::GetFileName($link.TargetPath) -ne 'LuXoGit.exe')) {" ^
    "    throw 'A different LuXoGit shortcut already exists in Start. Rename it first.'" ^
    "}" ^
    "$link.TargetPath = $exe;" ^
    "$link.WorkingDirectory = [IO.Path]::GetDirectoryName($exe);" ^
    "$link.Description = $description;" ^
    "$link.Save();" ^
    "if ($shell.CreateShortcut($path).TargetPath -ne $exe) { throw 'Could not verify the Start menu shortcut.' }" ^
    "} catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }"
if errorlevel 1 (
    set "result=1"
    goto done
)
echo Search for LuXoGit in Start. Keep the extracted folder in place.
:done
popd
if "%wait%"=="yes" pause
exit /b %result%
