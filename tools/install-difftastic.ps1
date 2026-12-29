# Optional per-user helper for the Structural view. No PATH or Git config changes.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
if ([Environment]::OSVersion.Platform -ne 'Win32NT' -or
    [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'This installer supports Windows x64 only.'
}
$version = '0.72.0'
if ($env:LOCALAPPDATA -notmatch '^(?:[a-zA-Z]:[\\/]|\\\\)') {
    throw 'Set LOCALAPPDATA to an absolute path.'
}
$folder = Join-Path $env:LOCALAPPDATA "LuXoGit\tools\difftastic\$version"
$exe = Join-Path $folder 'difft.exe'
$expected = 'cf61797a609f14b338788f64804302b1775842ed63c34f83233413acf4e18a99'
if (-not (Test-Path -LiteralPath $exe)) {
    $url = "https://github.com/Wilfred/difftastic/releases/download/$version/difft-$version-x86_64-pc-windows-msvc.zip"
    $download = Invoke-WebRequest -UseBasicParsing -Uri $url -TimeoutSec 90
    $stream = $download.RawContentStream
    $stream.Position = 0
    $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
    if ($hash -ne '7b6295a9a433ba79978b02ad4b4b27f955423b8eb379927409b9ff4e5156379e') {
        throw 'Difftastic archive checksum mismatch.'
    }
    $stream.Position = 0
    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipArchive]::new($stream)
    try {
        $entry = @($archive.Entries | Where-Object Name -eq 'difft.exe')
        if ($entry.Count -ne 1) { throw 'Unexpected Difftastic archive.' }
        [void][IO.Directory]::CreateDirectory($folder)
        $stage = Join-Path $folder ([IO.Path]::GetRandomFileName())
        try {
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry[0], $stage)
            if ((Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash -ne $expected) {
                throw 'Difftastic executable checksum mismatch.'
            }
            [IO.File]::Move($stage, $exe)
        } finally {
            if ([IO.File]::Exists($stage)) { [IO.File]::Delete($stage) }
        }
    } finally {
        $archive.Dispose()
    }
}
if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $expected) {
    throw "Unexpected executable at $exe. Check this file before using Structural view."
}
Write-Output "Difftastic $version ready at $exe"
