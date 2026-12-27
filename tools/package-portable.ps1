#Requires -Version 7.4
# Run from the workspace root after a Windows x64 release build.
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$')]
    [string]$Tag,
    [string]$Executable = 'target/release/luxogit.exe'
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

function New-FolioRepository([string]$Path) {
    # Start with empty templates so no local Git hooks or templates ship.
    git init --quiet --template= --initial-branch=main $Path
    git -C $Path config user.name 'Folio Tester'
    git -C $Path config user.email 'folio@example.org'
    git -C $Path config core.autocrlf false

    $toolbar = Join-Path $Path 'config/toolbar.toml'
    $base = @('[toolbar]', 'items = ["Open", "Save"]', 'compact = false')
    New-Item -ItemType Directory -Path "$Path/config", "$Path/src" | Out-Null
    Set-Content -LiteralPath $toolbar -Value $base
    git -C $Path add config
    git -C $Path commit --quiet --no-gpg-sign -m 'Add the editor toolbar'

    git -C $Path switch --quiet -c feature/share
    Set-Content -LiteralPath "$Path/src/targets.rs" -Value 'pub const TARGETS: &[&str] = &["Email", "Link"];'
    git -C $Path add src
    git -C $Path commit --quiet --no-gpg-sign -m 'Add share targets'
    Set-Content -LiteralPath "$Path/src/share.rs" -Value 'pub fn share() { println!("Share document"); }'
    Set-Content -LiteralPath $toolbar -Value ($base -replace '"Save"', '"Save", "Share"')
    git -C $Path add src config
    git -C $Path commit --quiet --no-gpg-sign -m 'Show Share in the toolbar'

    git -C $Path switch --quiet main
    Set-Content -LiteralPath $toolbar -Value ($base -replace '"Save"', '"Save", "Print"')
    git -C $Path commit --quiet --no-gpg-sign -am 'Add Print to the toolbar'
}

$output = New-Item -ItemType Directory -Force -Path 'target/portable'
$temp = [System.IO.Directory]::CreateTempSubdirectory('LuXoGit-')
try {
    $stage = New-Item -ItemType Directory -Path "$temp/package"
    Copy-Item -LiteralPath $Executable -Destination "$stage/LuXoGit.exe"
    Copy-Item -LiteralPath "$PSScriptRoot/tester-guide.txt" -Destination "$stage/README.txt"
    $revision = git rev-parse --short HEAD
    $changes = git log --no-merges -20 --format='- %s (%h)'
    Set-Content -LiteralPath "$stage/CHANGELOG.txt" -Value @(
        "LuXoGit $Tag ($revision)", '', 'Recent changes', $changes
    )
    New-FolioRepository "$stage/SampleRepository"

    # Compress-Archive can omit the hidden .git folder on Windows.
    $zip = "$temp/LuXoGit-$Tag-win64.zip"
    [System.IO.Compression.ZipFile]::CreateFromDirectory($stage.FullName, $zip)
    [System.IO.Compression.ZipFile]::ExtractToDirectory($zip, "$temp/check")
    if ((Get-FileHash -LiteralPath "$temp/check/LuXoGit.exe").Hash -ne (Get-FileHash -LiteralPath $Executable).Hash) {
        throw 'The packaged executable differs from the release build.'
    }
    $sample = "$temp/check/SampleRepository"
    if (!(Test-Path -LiteralPath "$sample/.git/HEAD")) { throw 'Missing sample Git history.' }
    git -C $sample fsck --strict
    if (git -C $sample remote) { throw 'The sample must have no remotes.' }
    if ((git -C $sample rev-list --left-right --count HEAD...feature/share) -ne "1`t2") {
        throw 'Expected one local and two incoming sample commits.'
    }
    if (git -C $sample status --porcelain) { throw 'The packaged sample has changes.' }
    Copy-Item -LiteralPath $zip -Destination $output.FullName -PassThru
} finally {
    if ($temp.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        $temp.Name.StartsWith('LuXoGit-') -and !$temp.LinkTarget) {
        Remove-Item -LiteralPath $temp.FullName -Recurse -Force
    }
}
