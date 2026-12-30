# escape=`
FROM mcr.microsoft.com/dotnet/framework/runtime:4.8.1-windowsservercore-ltsc2025

SHELL ["powershell.exe", "-NoLogo", "-NoProfile", "-Command", "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue';"]
COPY vs_buildtools.exe C:/install/
RUN $result = Start-Process C:\install\vs_buildtools.exe -Wait -PassThru -ArgumentList `
        '--quiet --wait --norestart --nocache --installPath C:\BuildTools --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.22621'; `
    if ($result.ExitCode -notin 0,3010) { throw $result.ExitCode }

COPY MinGit.zip powershell.zip rustup-init.exe C:/install/
ENV RUSTUP_HOME=C:\rustup CARGO_HOME=C:\cargo
RUN Expand-Archive C:\install\MinGit.zip -DestinationPath C:\git; `
    Expand-Archive C:\install\powershell.zip -DestinationPath C:\pwsh; `
    C:\install\rustup-init.exe -y --no-modify-path --default-host x86_64-pc-windows-msvc --profile minimal --component clippy,rustfmt; `
    if ($LASTEXITCODE) { throw 'Rust installation failed' }

COPY runner.zip C:/install/
RUN Expand-Archive C:\install\runner.zip -DestinationPath C:\actions; `
    icacls.exe C:\actions /grant 'ContainerUser:(OI)(CI)M' /T /Q; `
    if ($LASTEXITCODE) { throw 'Runner permissions failed' }

COPY launch.cmd C:/
USER ContainerUser
WORKDIR C:/actions
RUN cmd.exe /d /c C:\launch.cmd check; if ($LASTEXITCODE) { throw 'Windows toolchain check failed' }
ENTRYPOINT ["cmd.exe", "/d", "/c", "C:\\launch.cmd"]
