# Run from the workspace root with PowerShell 7.4+ after building with --features g4.
param(
    [ValidatePattern('^[a-zA-Z0-9_-]+$')][string]$Label = 'local',
    [ValidateRange(1, 10)][int]$Runs = 3,
    [switch]$IncludeGit,
    [switch]$Wide,
    [switch]$StartupOnly,
    [switch]$FreshPath,
    [string]$Executable = 'target/g4build/release/luxogit.exe'
)
$ErrorActionPreference = 'Stop'
if ($StartupOnly) {
    if ($Wide -or $IncludeGit) { throw 'StartupOnly runs without a repository.' }
    $fixture = '--g4-startup'
} else {
    $fixture = if ($Wide) { 'target/perf-wide' } else { 'target/perf-100k' }
    if (!(Test-Path -LiteralPath "$fixture/.git")) { throw "Create $fixture with tools/large_history.py first." }
}
$directory = New-Item -ItemType Directory -Force:(!$FreshPath) -Path "target/g4-results/$Label"
if ($FreshPath) {
    # One new executable name per group. Reuse it for the warm repeats.
    $copy = Join-Path $directory "$Label.exe"
    Copy-Item -LiteralPath $Executable -Destination $copy
    $Executable = $copy
}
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
    if ($Wide) { $options.ArgumentList += '--wide' }
    $timeline = [Collections.Generic.List[object]]::new()
    $process = Start-Process @options
    $start = $process.StartTime.ToUniversalTime()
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
            $elapsed = [int]([DateTime]::UtcNow - $start).TotalMilliseconds
            $working = $process.WorkingSet64
            $private = $process.PrivateMemorySize64
            # The process can exit between WaitForExit and the counter reads.
            if ($null -eq $working -or $null -eq $private) {
                if ($process.HasExited) { break }
                throw 'LuXoGit memory counters were unavailable.'
            }
            $peak = [Math]::Max($peak, $process.PeakWorkingSet64)
            $privatePeak = [Math]::Max($privatePeak, $private)
            $bytes = $null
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
                $treePrivate = [Math]::Max($treePrivate, ($bytes + $private))
            }
            $timeline.Add([pscustomobject]@{
                elapsed_ms = $elapsed
                working_bytes = $working
                private_bytes = $private
                peak_working_bytes = $peak
                git_private_bytes = $bytes
            })
            $samples++
        } catch {
            if (!$process.HasExited) { throw }
        }
    }
    $process.WaitForExit()
    $timeline | Export-Csv -LiteralPath (Join-Path $directory "$n.csv")
    $complete = if ($StartupOnly) { '"startup_only"' } else { '"sidebar_off"' }
    if ($process.ExitCode -ne 0 -or !(Select-String -Quiet -LiteralPath $out -SimpleMatch $complete)) {
        Get-Content -LiteralPath $out, $err
        throw "Incomplete run $n (exit code $($process.ExitCode))"
    }
    $root = Get-Content -LiteralPath $out | ConvertFrom-Json | Where-Object phase -eq 'root'
    if (!$StartupOnly -and $root.lanes -ne ($Wide ? 256 : 2)) { throw "Unexpected lane count $($root.lanes)" }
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
