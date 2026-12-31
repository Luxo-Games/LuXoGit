#Requires -Version 7.3
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Windows', 'Linux')][string]$Platform,
    [Parameter(Mandatory)][string]$DataRoot,
    [switch]$Prepare
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Start this script on the Windows host.' }
$DataRoot = (Resolve-Path -LiteralPath $DataRoot).Path
Set-Location -LiteralPath $DataRoot
if ((git rev-parse --is-inside-work-tree 2>$null) -eq 'true') { throw 'Keep runner data outside Git checkouts.' }
$os = $Platform.ToLowerInvariant()
$label = "luxogit-docker-$os"
$repository = 'https://api.github.com/repos/Luxo-Games/LuXoGit'
$context = "$DataRoot\build\$os"
$ticket = "$DataRoot\$os.jit"
$env:GCM_INTERACTIVE = 'never'
$env:WSL_UTF8 = '1'
$wsl = @('--distribution', 'LuXoGit-CI', '--user', 'root', '--cd', '/', '--exec')

function Get-GitHubAccess {
    $accounts = @(git credential-manager github list)
    if ($LASTEXITCODE -or $accounts.Count -ne 1) { throw 'Expected one signed-in GitHub account in Git Credential Manager.' }
    $credential = "protocol=https`nhost=github.com`nusername=$($accounts[0])`n`n" | git credential-manager get
    $password = $credential | Where-Object { $_.StartsWith('password=') }
    if ($LASTEXITCODE -or !$password) { throw 'GitHub sign-in unavailable.' }
    $api = @{
        Authentication = 'Bearer'
        Token = ConvertTo-SecureString $password.Substring(9) -AsPlainText -Force
        MaximumRedirection = 0
        TimeoutSec = 30
        Headers = @{ Accept = 'application/vnd.github+json' }
    }
    $repo = Invoke-RestMethod @api -Uri $repository
    if (!$repo.private -or !$repo.permissions.admin) { throw 'Requires a private LuXoGit repository and repository admin access.' }
    return $api
}

function Save-VerifiedFile($Name, $Url, $Sha256) {
    $path = Join-Path $context $Name
    if ($Sha256 -notmatch '^[a-f0-9]{64}$') { throw "Missing SHA-256 for $Name." }
    if ((Test-Path -LiteralPath $path) -and (Get-FileHash -LiteralPath $path).Hash -eq $Sha256) { return }
    Write-Host "Downloading $Name"
    curl.exe --proto '=https' --fail --silent --show-error --location --retry 3 --output $path $Url
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $path).Hash -ne $Sha256) { throw "Failed to verify $Name." }
}

function Initialize-BuildContext {
    $api = Get-GitHubAccess
    $target = if ($os -eq 'windows') { 'win' } else { 'linux' }
    $packages = Invoke-RestMethod @api -Uri "$repository/actions/runners/downloads"
    $package = $packages | Where-Object { $_.os -eq $target -and $_.architecture -eq 'x64' }
    if ($package.download_url -notlike 'https://github.com/actions/runner/releases/download/*') { throw 'Unexpected runner URL.' }
    $null = New-Item -ItemType Directory -Force -Path $context
    Copy-Item -LiteralPath "$PSScriptRoot\$os\Dockerfile" -Destination $context
    if ($os -eq 'linux') {
        Save-VerifiedFile runner.tar.gz $package.download_url $package.sha256_checksum
        return
    }
    Copy-Item -LiteralPath "$PSScriptRoot\windows\launch.cmd" -Destination $context
    Save-VerifiedFile runner.zip $package.download_url $package.sha256_checksum
    Save-VerifiedFile MinGit.zip 'https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/MinGit-2.56.1.2-64-bit.zip' 'e9a9cad9be796c049d2bf709aadb728d85615011675b8e0c67548bda66f30d28'
    Save-VerifiedFile powershell.zip 'https://github.com/PowerShell/PowerShell/releases/download/v7.7.1/PowerShell-7.7.1-win-x64.zip' '8f4c3878c8da9a5a599c23294fd585ab3c4269a4ec140cf18b7904cdca132a48'
    Save-VerifiedFile rustup-init.exe 'https://static.rust-lang.org/rustup/archive/1.29.4/x86_64-pc-windows-msvc/rustup-init.exe' '0dc87b5146cae6cc2f7dd73ba0c44d5937cdbb50b3937d6a5bb3b9a8f303876b'
    $sha = '83fd908a87523ed6430a7ab69473ff075ee55f04b69d7c6ee0cee1b9a30aa2f0'
    Save-VerifiedFile vs_buildtools.exe "https://download.visualstudio.microsoft.com/download/pr/818333a1-5ddd-4c7f-90ab-8c5c9d9fe944/$sha/vs_BuildTools.exe" $sha
}

function Get-JobConfiguration {
    $api = Get-GitHubAccess
    if (Test-Path -LiteralPath $ticket) {
        # A pre-registered runner might have expired while the PC was off.
        $saved = Get-Content -LiteralPath $ticket -Raw | ConvertFrom-Json
        $runner = Invoke-RestMethod @api -Uri "$repository/actions/runners/$([long]$saved.id)" -SkipHttpErrorCheck -StatusCodeVariable status
        if ($status -eq 200) {
            if ($runner.name -ne $saved.name -or $runner.status -ne 'offline' -or $runner.busy) { throw 'Prepared runner is already in use or changed.' }
            return $saved
        }
        if ($status -ne 404) { throw "Unable to check runner status (HTTP $status)." }
    }
    $body = @{
        name = "$label-$([guid]::NewGuid().ToString('N').Substring(0,8))"
        runner_group_id = 1
        labels = @('self-hosted', $os, 'X64', $label)
        work_folder = '_work'
    }
    $jit = Invoke-RestMethod @api -Uri "$repository/actions/runners/generate-jitconfig" -Method Post `
        -ContentType 'application/json' -Body ($body | ConvertTo-Json)
    if (!$jit.encoded_jit_config -or $jit.runner.name -ne $body.name) { throw 'Missing runner configuration.' }
    # Windows DPAPI binds the prepared job to the current Windows user.
    return @{
        id = $jit.runner.id
        name = $jit.runner.name
        config = $jit.encoded_jit_config | ConvertTo-SecureString -AsPlainText -Force | ConvertFrom-SecureString
    }
}

function Initialize-LinuxEngine {
    $distros = @(wsl.exe --list --quiet | ForEach-Object { ($_ -replace '\x00','').Trim() })
    if ($LASTEXITCODE) { throw 'Cannot query WSL distributions.' }
    if ($distros -contains 'LuXoGit-CI') {
        if (!(Test-Path -LiteralPath "$DataRoot\linux-data\ext4.vhdx")) {
            throw 'LuXoGit-CI exists outside this installation. Refusing to modify it.'
        }
    } else {
        $ubuntu = "$DataRoot\install\ubuntu.wsl"
        if ((Get-FileHash -LiteralPath $ubuntu).Hash -ne 'bb415d824822c4b878125729af451a5d18fb13d1cf5cbed9a7393ad64ac6039e') {
            throw 'Ubuntu 24.04 image checksum mismatch.'
        }
        wsl.exe --import LuXoGit-CI "$DataRoot\linux-data" $ubuntu --version 2
        if ($LASTEXITCODE) { throw 'WSL import failed. Check that Windows has restarted after enabling virtualization.' }
    }
    wsl.exe @wsl /bin/bash -ec 'if ! test -x /usr/bin/docker; then apt-get update; DEBIAN_FRONTEND=noninteractive apt-get install -y docker.io; fi; service docker start'
    if ($LASTEXITCODE) { throw 'Docker failed to start in LuXoGit-CI.' }
}

function Initialize-WindowsEngine([string]$Docker, [string[]]$Prefix, [int]$TimeoutSeconds = 600) {
    # Desktop's own readiness ping can time out even while the build pipe is serving requests.
    $info = [Diagnostics.ProcessStartInfo]::new($Docker)
    foreach ($arg in $Prefix + @('info', '--format', '{{.OSType}}')) { $info.ArgumentList.Add($arg) }
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true

    $timer = [Diagnostics.Stopwatch]::StartNew()
    $requested = $false
    $limit = $TimeoutSeconds * 1000
    while ($timer.ElapsedMilliseconds -lt $limit) {
        $probe = [Diagnostics.Process]::Start($info)
        try {
            $stdout = $probe.StandardOutput.ReadToEndAsync()
            $stderr = $probe.StandardError.ReadToEndAsync()
            # A stalled pipe must not hold the runner lock indefinitely.
            $remaining = [Math]::Max(0L, $limit - $timer.ElapsedMilliseconds)
            if (!$probe.WaitForExit([int][Math]::Min(10000L, $remaining))) {
                $probe.Kill()
                $reason = 'docker info timed out.'
            } elseif ($probe.ExitCode -eq 0) {
                $engine = $stdout.Result.Trim()
                if ($engine -eq 'windows') { return }
                throw "Expected the Windows Docker engine, got '$engine'. Switch Docker Desktop to Windows containers."
            } else {
                $reason = $stderr.Result.Trim()
            }
        } finally {
            $probe.Dispose()
        }

        if ($timer.ElapsedMilliseconds -ge $limit) { break }
        if (!$requested) {
            Write-Host 'Starting Docker Desktop. Review its agreement if prompted.'
            & $Docker desktop start --detach --timeout 15
            if ($LASTEXITCODE) { Write-Warning 'Docker Desktop reported a startup error. Waiting for the Windows engine.' }
            $requested = $true
        }
        Start-Sleep -Milliseconds ([Math]::Clamp($limit - $timer.ElapsedMilliseconds, 0L, 3000L))
    }
    throw "Windows Docker engine unavailable after $TimeoutSeconds seconds. Check Docker Desktop and retry. $reason"
}

function Start-Worker {
    $image = "luxogit-ci-$os"
    if ($os -eq 'windows') {
        $docker = "$env:ProgramFiles\Docker\Docker\resources\bin\docker.exe"
        $prefix = @('--host', 'npipe:////./pipe/docker_engine')
        $options = @('--isolation=hyperv', '--memory=8g')
        $env:DOCKER_BUILDKIT = '0'
        Initialize-WindowsEngine $docker $prefix
        $build = @('build', '--pull', '--isolation=hyperv', '--memory=6g', '-t', $image, $context)
    } else {
        Initialize-LinuxEngine
        $docker = 'wsl.exe'
        $prefix = $wsl + '/usr/bin/docker'
        $engine = & $docker @prefix info --format '{{.OSType}}'
        if ($LASTEXITCODE -or $engine -ne $os) { throw 'Expected the Linux Docker engine in LuXoGit-CI.' }
        $options = @('--cap-drop=ALL', '--security-opt=no-new-privileges', '--memory=8g')
        $path = wsl.exe @wsl wslpath -a -u $context
        if ($LASTEXITCODE) { throw 'Cannot locate the Linux build context.' }
        $build = @('build', '--pull', '-t', $image, $path.Trim())
    }
    & $docker @prefix @build
    if ($LASTEXITCODE) { throw 'Runner image build failed.' }

    while ($true) {
        $job = Get-JobConfiguration
        $config = $job.config | ConvertTo-SecureString | ConvertFrom-SecureString -AsPlainText
        if (Test-Path -LiteralPath $ticket) { Remove-Item -LiteralPath $ticket }
        Write-Host "Starting $($job.name). Press Ctrl+C to stop."
        $started = [DateTime]::UtcNow
        try {
            $config | & $docker @prefix run --rm -i --name $job.name @options $image
            if ($LASTEXITCODE) { throw "Runner exited with code $LASTEXITCODE." }
            if (([DateTime]::UtcNow - $started).TotalSeconds -lt 5) { throw 'Runner quit immediately. Check its output before starting again.' }
        } finally {
            $config = $null
            & $docker @prefix stop $job.name 2>$null | Out-Null
        }
    }
}

$lock = [IO.File]::Open("$DataRoot\$os.lock", 'OpenOrCreate', 'ReadWrite', 'None')
try {
    Initialize-BuildContext
    if ($Prepare) {
        $job = Get-JobConfiguration
        $job | ConvertTo-Json | Set-Content -LiteralPath $ticket
        Write-Host "Prepared $($job.name) (ID $($job.id))"
    } else {
        Start-Worker
    }
} finally {
    $lock.Dispose()
}
