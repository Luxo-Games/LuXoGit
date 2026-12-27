# Run from the workspace root with PowerShell 7.4+ after building with --features g4.
param(
    [ValidatePattern('^[a-zA-Z0-9_-]+$')][string]$Label = 'local',
    [ValidateRange(1, 10)][int]$Runs = 3,
    [switch]$IncludeGit,
    [string]$Executable = 'target/g4build/release/luxogit.exe'
)
$ErrorActionPreference = 'Stop'
$fixture = 'target/perf-100k'
if (!(Test-Path -LiteralPath "$fixture/.git")) { throw 'Create the fixture with tools/large_history.py first.' }
$directory = New-Item -ItemType Directory -Force -Path "target/g4-results/$Label"
for ($n = 1; $n -le $Runs; $n++) {
    $out = Join-Path $directory "$n.jsonl"
    $err = Join-Path $directory "$n.stderr"
    $options = @{
        FilePath = (Resolve-Path -LiteralPath $Executable).Path
        WorkingDirectory = $PWD
        ArgumentList = $fixture,'--g4'
        WindowStyle = 'Hidden'
        PassThru = $true
        Environment = @{LOCALAPPDATA = $directory.FullName}
        RedirectStandardOutput = $out
        RedirectStandardError = $err
    }
    $process = Start-Process @options
    $peak = 0L
    $privatePeak = 0L
    $samples = 0
    $treePrivate = 0L
    $gitPrivate = 0L
    $withGit = 0
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (!$process.WaitForExit(20)) {
        if ($timer.Elapsed.TotalSeconds -gt 180) {
            throw "Run $n timed out. Check that the executable was built with --features g4. Process $($process.Id) is still running."
        }
        $process.Refresh()
        try {
            $peak = [Math]::Max($peak, $process.PeakWorkingSet64)
            $privatePeak = [Math]::Max($privatePeak, $process.PrivateMemorySize64)
            # Use a separate diagnostic run for this more expensive sample.
            # On Windows the Git launcher can start another git.exe.
            if ($IncludeGit -and $samples % 3 -eq 0) {
                $bytes = 0L
                foreach ($child in (Get-Process -Name git -ErrorAction SilentlyContinue)) {
                    if ($child.HasExited) { continue }
                    $ancestor = $child.Parent
                    while ($ancestor -and $ancestor.ProcessName -eq 'git') {
                        $ancestor = $ancestor.Parent
                    }
                    if ($ancestor.Id -eq $process.Id) {
                        $bytes += $child.PrivateMemorySize64
                    }
                }
                if ($bytes -gt 0) { $withGit++ }
                $gitPrivate = [Math]::Max($gitPrivate, $bytes)
                $treePrivate = [Math]::Max($treePrivate, ($bytes + $process.PrivateMemorySize64))
            }
            $samples++
        } catch {
            if (!$process.HasExited) { throw }
        }
    }
    $process.WaitForExit()
    if ($process.ExitCode -ne 0 -or !(Select-String -Quiet -LiteralPath $out -SimpleMatch '"sidebar_off"')) {
        Get-Content -LiteralPath $out, $err
        throw "Incomplete run $n (exit code $($process.ExitCode))"
    }
    $memory = [ordered]@{
        phase = 'memory'
        peak_working_set_mib = [Math]::Round($peak / 1MB, 2)
        sampled_private_mib = [Math]::Round($privatePeak / 1MB, 2)
        samples = $samples
    }
    if ($IncludeGit) {
        if (!$withGit) { throw 'No Git child samples were available.' }
        $memory.git_samples = $withGit
        $memory.git_private_mib = [Math]::Round($gitPrivate / 1MB, 2)
        $memory.combined_private_mib = [Math]::Round($treePrivate / 1MB, 2)
    }
    Add-Content -LiteralPath $out -Value ($memory | ConvertTo-Json -Compress)
    Write-Output "Run $n saved to $out"
    Get-Content -LiteralPath $out
}
