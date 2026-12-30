@echo off
call C:\BuildTools\VC\Auxiliary\Build\vcvars64.bat >nul || exit /b 1
set "PATH=C:\pwsh;C:\git\cmd;C:\cargo\bin;%PATH%;C:\git\usr\bin"
set "CARGO_HOME=%USERPROFILE%\.cargo"
if "%1"=="check" (
    git --no-lazy-fetch --version || exit /b 1
    cargo clippy --version || exit /b 1
    cargo fmt --version || exit /b 1
    where rc.exe || exit /b 1
    where cl.exe || exit /b 1
    pwsh.exe -NoProfile -Command "./bin/Runner.Listener.exe --version; exit $LASTEXITCODE"
    exit /b
)
pwsh.exe -NoLogo -NoProfile -NonInteractive -Command "$env:ACTIONS_RUNNER_INPUT_JITCONFIG = [Console]::ReadLine(); if (!$env:ACTIONS_RUNNER_INPUT_JITCONFIG) { throw 'Missing configuration' }; ./bin/Runner.Listener.exe run; exit $LASTEXITCODE"
exit /b %errorlevel%
