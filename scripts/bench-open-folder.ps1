# Time from starting Seek to a restored folder's list on screen, as
# rustyfiles' README measures "opening a folder": a new process each run
# ("from scratch"), the folder and the program already in Windows' file
# cache (one warm-up run), median of the measured runs.
#
# Needs a build with the benchmarks feature:
#   cargo build --release -p seek --features benchmarks
# Usage:
#   scripts/bench-open-folder.ps1 -Executable target\...\release\seek.exe [-Runs 3]
param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [int]$Runs = 3,
    [string]$Fixtures = '.bench-data/open-folder',
    [string]$Output = '',
    # Only these cases (by name: empty, files-1000, files-10000, files-100000, pictures-2000).
    [string[]]$Only = @()
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
New-Item -ItemType Directory -Force $Fixtures | Out-Null
$root = (Resolve-Path -LiteralPath $Fixtures).Path

function New-Fixture([string]$Name, [int]$Count, [string]$Kind) {
    $folder = Join-Path $root $Name
    $marker = Join-Path $root "$Name.ready"
    if (Test-Path -LiteralPath $marker) { return $folder }
    if (Test-Path -LiteralPath $folder) { Remove-Item -Recurse -Force -LiteralPath $folder }
    New-Item -ItemType Directory -Force $folder | Out-Null
    # Python writes 100,000 files in seconds; PowerShell would take minutes.
    $py = @"
import os, sys, zlib, struct
folder, count, kind = sys.argv[1], int(sys.argv[2]), sys.argv[3]
def png(seed):
    rows = b''.join(b'\x00' + b''.join(bytes(((x * 4 + seed) % 256, (y * 4) % 256, (x + y + seed) % 256)) for x in range(64)) for y in range(64))
    def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', 64, 64, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b'')
for i in range(count):
    if kind == 'pictures':
        open(os.path.join(folder, f'IMG_{i:05d}.png'), 'wb').write(png(i))
    else:
        open(os.path.join(folder, f'file-{i:06d}.txt'), 'wb').write(b'x' * (i % 512))
"@
    $script = Join-Path $root 'make-fixture.py'
    Set-Content -LiteralPath $script -Value $py -Encoding utf8
    & python -I $script $folder $Count $Kind
    if ($LASTEXITCODE -ne 0) { throw "fixture $Name failed" }
    Set-Content -LiteralPath $marker -Value $Count
    return $folder
}

function Write-Profile([string]$Folder, [string]$Data) {
    if (Test-Path -LiteralPath $Data) { Remove-Item -Recurse -Force -LiteralPath $Data }
    New-Item -ItemType Directory -Force $Data | Out-Null
    $bytes = [Text.Encoding]::UTF8.GetBytes($Folder) | ForEach-Object { [int]$_ }
    $tab = [ordered]@{ id = 10; query = ''; scope = $bytes; view = 'list'; content = $false; largest = $null; normal = $null; sort = $null
        history = @([ordered]@{ query = ''; scope = $bytes }); history_position = 0; list_offset = @(0, 0); grid_offset = @(0, 0); selected = $null; expanded = @() }
    $session = [ordered]@{ version = 1; active = 1; root = [ordered]@{ kind = 'pane'; id = 1 }
        panes = @([ordered]@{ id = 1; active_tab = 10; tabs = @($tab) }); next_id = 20; documents = @() }
    ($session | ConvertTo-Json -Depth 8 -Compress) | Set-Content -LiteralPath (Join-Path $Data 'pane-session.json') -Encoding ascii
    '{"restore_layout":true}' | Set-Content -LiteralPath (Join-Path $Data 'settings.json') -Encoding ascii
}

function Measure-Open([string]$Folder, [int]$Count) {
    $data = Join-Path $root 'profile'
    Write-Profile $Folder $data
    $trace = Join-Path $root "trace-$([DateTime]::UtcNow.Ticks).ndjson"
    $launched = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $p = Start-Process -FilePath $exe -PassThru -ArgumentList @(
        '--root', "`"$Folder`"", '--data', "`"$data`"", '--metrics', "`"$trace`"", '--trace-frames')
    try {
        $deadline = [Diagnostics.Stopwatch]::StartNew()
        while ($deadline.Elapsed.TotalSeconds -lt 60) {
            Start-Sleep -Milliseconds 50
            if (-not (Test-Path -LiteralPath $trace)) { continue }
            $stream = [IO.File]::Open($trace, 'Open', 'Read', 'ReadWrite')
            $reader = New-Object IO.StreamReader($stream)
            try { $lines = $reader.ReadToEnd().Split("`n") } finally { $reader.Dispose() }
            $records = foreach ($line in $lines) { try { $line | ConvertFrom-Json } catch {} }
            $boot = $records | Where-Object { $_.unix_ms } | Select-Object -First 1
            $shown = $null
            # Rows restored before the first frame: the frame after them.
            $restored = $records | Where-Object { $_.interaction -eq 'restored_rows' -and $_.detail.rows -eq $Count } | Select-Object -First 1
            if ($restored -and $boot) {
                $frame = $records | Where-Object { $_.frame_entry_ms -and $_.frame_entry_ms -ge $restored.entry_ms } | Select-Object -First 1
                if ($frame) { $shown = $boot.unix_ms - $boot.entry_ms + $frame.frame_entry_ms }
            }
            # Or rows from the backend, presented.
            $applied = $records | Where-Object { $null -ne $_.row_count -and $_.row_count -eq $Count -and $_.presented_unix_ms } | Select-Object -First 1
            if ($applied -and (-not $shown -or $applied.presented_unix_ms -lt $shown)) { $shown = $applied.presented_unix_ms }
            if ($shown) {
                Start-Sleep -Milliseconds 300
                $p.Refresh()
                $memory = [math]::Round((Get-Counter "\Process($($p.ProcessName))\Working Set - Private" -ErrorAction SilentlyContinue).CounterSamples[0].CookedValue / 1MB)
                # Settled, as rustyfiles' README measures it (Task Manager's
                # private working set once the window is still).
                Start-Sleep -Milliseconds 1700
                $settled = [math]::Round((Get-Counter "\Process($($p.ProcessName))\Working Set - Private" -ErrorAction SilentlyContinue).CounterSamples[0].CookedValue / 1MB)
                return [pscustomobject]@{ ms = [math]::Round($shown - $launched); memory_mb = $memory; settled_mb = $settled }
            }
        }
        throw "no list for $Folder within 60 s"
    } finally {
        if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() }
        Remove-Item -LiteralPath $trace -ErrorAction SilentlyContinue
    }
}

$cases = @(
    @{ name = 'empty'; files = 0; kind = 'files'; label = 'Empty folder' },
    @{ name = 'files-1000'; files = 1000; kind = 'files'; label = '1,000 files' },
    @{ name = 'files-10000'; files = 10000; kind = 'files'; label = '10,000 files' },
    @{ name = 'files-100000'; files = 100000; kind = 'files'; label = '100,000 files' },
    @{ name = 'pictures-2000'; files = 2000; kind = 'pictures'; label = '2,000 pictures' }
)
if ($Only.Count -gt 0) { $cases = $cases | Where-Object { $Only -contains $_.name } }
$results = foreach ($case in $cases) {
    $folder = New-Fixture $case.name $case.files $case.kind
    Measure-Open $folder $case.files | Out-Null # warm-up: file cache, program pages
    $samples = foreach ($i in 1..$Runs) { Measure-Open $folder $case.files }
    $sorted = $samples | Sort-Object ms
    $median = $sorted[[int][math]::Floor(($sorted.Count - 1) / 2)]
    [pscustomobject]@{ folder = $case.label; median_ms = $median.ms; runs_ms = ($samples.ms -join ', '); memory_mb = $median.memory_mb; settled_mb = $median.settled_mb }
}
$results | Format-Table -AutoSize
if ($Output) { $results | ConvertTo-Json | Set-Content -LiteralPath $Output -Encoding utf8 }
