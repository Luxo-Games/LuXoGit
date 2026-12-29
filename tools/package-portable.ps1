#Requires -Version 7.4
# Run from the workspace root after a release build.
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$')]
    [string]$Tag,
    [ValidateSet('win64', 'linux-x86_64')]
    [string]$Platform = ($IsLinux ? 'linux-x86_64' : 'win64'),
    [string]$Executable = ($Platform -eq 'win64' ? 'target/release/luxogit.exe' : 'target/release/luxogit')
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$linuxBuild = $Platform -eq 'linux-x86_64'

function Write-PackageText([string]$Path, [string[]]$Lines) {
    $eol = $linuxBuild ? "`n" : "`r`n"
    [IO.File]::WriteAllText($Path, ($Lines -join $eol) + $eol)
}

function Get-VerifiedDependency([string]$Url, [string]$Name, [string]$Sha256) {
    $cache = New-Item -ItemType Directory -Force -Path 'target/package-deps'
    $path = Join-Path $cache.FullName $Name
    if (!(Test-Path -LiteralPath $path)) {
        $download = Join-Path $temp.FullName $Name
        Invoke-WebRequest -Uri $Url -OutFile $download -TimeoutSec 180 `
            -MaximumRetryCount 3 -RetryIntervalSec 5
        if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $Sha256) {
            throw "Download checksum mismatch for $Name."
        }
        Copy-Item -LiteralPath $download -Destination $path
    }
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $Sha256) {
        throw "Unexpected checksum for $path. Check the cached dependency."
    }
    return $path
}

function Add-LinuxCredentialManager([string]$Stage) {
    # Keep the native runtime libraries and upstream notices with the executable.
    $version = '3.0.2'
    $name = "gcm-linux-x64-$version.tar.gz"
    $archive = Get-VerifiedDependency `
        "https://github.com/git-ecosystem/git-credential-manager/releases/download/v$version/$name" `
        $name 'b8e59e22a830006ca4d93e34513effbb2d9fc0c45d9ccf40395eaab7c4c1b97e'
    $license = Get-VerifiedDependency `
        "https://raw.githubusercontent.com/git-ecosystem/git-credential-manager/v$version/LICENSE" `
        "gcm-$version-LICENSE" 'b47f1a8a744ecdc7a3da35804f88552805d33f51a726b87a2105acdfae406b07'
    $folder = New-Item -ItemType Directory -Force -Path "$Stage/libexec/gcm"
    tar -xzf $archive -C $folder.FullName ./git-credential-manager ./libSkiaSharp.so `
        ./libHarfBuzzSharp.so ./libmsalruntime.so ./NOTICE
    Copy-Item -LiteralPath $license -Destination "$folder/LICENSE"
    Write-PackageText "$folder/VERSION" @($version)
}

function New-LinuxArchive([string]$Source, [string]$Archive, [string]$Folder) {
    # Set POSIX modes explicitly, including when packaging a cross-build on Windows.
    $stream = [IO.File]::Create($Archive)
    $gzip = [IO.Compression.GZipStream]::new($stream, [IO.Compression.CompressionLevel]::Optimal)
    $tar = [System.Formats.Tar.TarWriter]::new($gzip)
    try {
        foreach ($file in Get-ChildItem -LiteralPath $Source -File -Recurse -Force) {
            $path = [IO.Path]::GetRelativePath($Source, $file.FullName).Replace('\', '/')
            $entry = [System.Formats.Tar.PaxTarEntry]::new(
                [System.Formats.Tar.TarEntryType]::RegularFile, "$Folder/$path"
            )
            $mode = $path -cin @('luxogit', 'setup.sh', 'libexec/gcm/git-credential-manager') ? '755' : '644'
            $entry.Mode = [IO.UnixFileMode][Convert]::ToInt32($mode, 8)
            $entry.DataStream = $file.OpenRead()
            try { $tar.WriteEntry($entry) } finally { $entry.DataStream.Dispose() }
        }
    } finally {
        $tar.Dispose()
    }
}

function New-FolioRepository([string]$Path) {
    # Start with empty templates so no local Git hooks or templates ship.
    git init --quiet --template= --initial-branch=main $Path
    git -C $Path config user.name 'Folio Tester'
    git -C $Path config user.email 'folio@example.org'
    git -C $Path config core.autocrlf false

    $toolbar = Join-Path $Path 'config/toolbar.toml'
    $base = @('[toolbar]', 'items = ["Open", "Save"]', 'compact = false')
    New-Item -ItemType Directory -Path "$Path/config", "$Path/src" | Out-Null
    Write-PackageText $toolbar $base
    git -C $Path add config
    git -C $Path commit --quiet --no-gpg-sign -m 'Add the editor toolbar'

    git -C $Path switch --quiet -c feature/share
    Write-PackageText "$Path/src/targets.rs" 'pub const TARGETS: &[&str] = &["Email", "Link"];'
    git -C $Path add src
    git -C $Path commit --quiet --no-gpg-sign -m 'Add share targets'
    Write-PackageText "$Path/src/share.rs" 'pub fn share() { println!("Share document"); }'
    Write-PackageText $toolbar ($base -replace '"Save"', '"Save", "Share"')
    git -C $Path add src config
    git -C $Path commit --quiet --no-gpg-sign -m 'Show Share in the toolbar'

    git -C $Path switch --quiet main
    Write-PackageText $toolbar ($base -replace '"Save"', '"Save", "Print"')
    git -C $Path commit --quiet --no-gpg-sign -am 'Add Print to the toolbar'
    if ($linuxBuild -and $IsWindows) {
        git -C $Path config core.filemode true
        git -C $Path config core.ignorecase false
        git -C $Path config core.symlinks true
    }
}

$output = New-Item -ItemType Directory -Force -Path 'target/portable'
$temp = [System.IO.Directory]::CreateTempSubdirectory('LuXoGit-')
try {
    $stage = New-Item -ItemType Directory -Path "$temp/package"
    $binary = $linuxBuild ? 'luxogit' : 'LuXoGit.exe'
    $guide = $linuxBuild ? 'tester-guide-linux.txt' : 'tester-guide.txt'
    $setup = $linuxBuild ? 'setup.sh' : 'setup.cmd'
    Copy-Item -LiteralPath $Executable -Destination "$stage/$binary"
    $scriptLines = Get-Content -LiteralPath "$PSScriptRoot/$setup"
    if ($linuxBuild) {
        # Older updaters reject extra archive entries. Ship the icon inside setup.sh.
        $cup = [IO.File]::ReadAllBytes("$PSScriptRoot/../LuXoGit Design/Figures/LuXoGit cup.svg")
        $scriptLines = $scriptLines -replace 'cup_base64=$', ('cup_base64=' + [Convert]::ToBase64String($cup))
    }
    Write-PackageText "$stage/$setup" $scriptLines
    Write-PackageText "$stage/README.txt" (Get-Content -LiteralPath "$PSScriptRoot/$guide")
    $revision = git rev-parse --short HEAD
    if ($env:LUXOGIT_UPDATE_BASE) {
        if ($env:LUXOGIT_RELEASE_TAG -cne $Tag -or [string]::IsNullOrWhiteSpace($env:LUXOGIT_UPDATE_NOTES)) {
            throw 'Distribution packages need a matching release tag and approved LUXOGIT_UPDATE_NOTES.'
        }
        # Commit subjects can contain private development information.
        $changes = $env:LUXOGIT_UPDATE_NOTES.Trim() -split '\r?\n'
    } else {
        $changes = git log --no-merges -20 --format='- %s (%h)'
    }
    Write-PackageText "$stage/CHANGELOG.txt" @(
        "LuXoGit $Tag ($revision)", '', 'Recent changes', $changes
    )
    New-FolioRepository "$stage/SampleRepository"

    $name = "LuXoGit-$Tag-$Platform"
    $check = "$temp/check"
    if ($linuxBuild) {
        $header = Get-Content -LiteralPath "$stage/$binary" -AsByteStream -TotalCount 20
        # ELF64, little endian, executable or PIE, EM_X86_64.
        if ([Convert]::ToHexString([byte[]]$header) -notmatch '^7F454C460201.{20}(02|03)003E00$') {
            throw 'Expected an x86-64 Linux ELF executable.'
        }
        Add-LinuxCredentialManager $stage.FullName
        $archive = "$temp/$name.tar.gz"
        New-LinuxArchive $stage.FullName $archive $name
        New-Item -ItemType Directory -Path $check | Out-Null
        tar -xzf $archive -C $check --strip-components=1
        foreach ($file in Get-ChildItem -LiteralPath "$stage/libexec/gcm" -File) {
            if ((Get-FileHash -LiteralPath "$check/libexec/gcm/$($file.Name)").Hash -ne
                (Get-FileHash -LiteralPath $file.FullName).Hash) {
                throw "Packaged GCM file differs from upstream: $($file.Name)"
            }
        }
        if ($IsLinux) {
            /usr/bin/test -x "$check/$binary"
            /usr/bin/test -x "$check/$setup"
            /usr/bin/test -x "$check/libexec/gcm/git-credential-manager"
        }
    } else {
        # Compress-Archive can omit the hidden .git folder on Windows.
        $archive = "$temp/$name.zip"
        [IO.Compression.ZipFile]::CreateFromDirectory($stage.FullName, $archive)
        [IO.Compression.ZipFile]::ExtractToDirectory($archive, $check)
    }
    if ((Get-FileHash -LiteralPath "$check/$binary").Hash -ne (Get-FileHash -LiteralPath $Executable).Hash) {
        throw 'The packaged executable differs from the release build.'
    }
    if ((Get-FileHash -LiteralPath "$check/$setup").Hash -ne (Get-FileHash -LiteralPath "$stage/$setup").Hash) {
        throw 'The packaged setup script differs from the staged copy.'
    }
    $sample = "$check/SampleRepository"
    if (!(Test-Path -LiteralPath "$sample/.git/HEAD")) { throw 'Missing sample Git history.' }
    git -C $sample fsck --strict
    if (git -C $sample remote) { throw 'The sample must have no remotes.' }
    if ((git -C $sample rev-list --left-right --count HEAD...feature/share) -ne "1`t2") {
        throw 'Expected one local and two incoming sample commits.'
    }
    if (git -C $sample status --porcelain) { throw 'The packaged sample has changes.' }
    $package = Copy-Item -LiteralPath $archive -Destination $output.FullName -PassThru
    $hash = (Get-FileHash -LiteralPath $package.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-PackageText "$($package.FullName).sha256" "$hash  $($package.Name)"
    $package
} finally {
    if ($temp.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        $temp.Name.StartsWith('LuXoGit-') -and !$temp.LinkTarget) {
        Remove-Item -LiteralPath $temp.FullName -Recurse -Force
    }
}
