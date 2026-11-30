# The launcher's look at this PC (launchers\Play GTA 6.cmd runs it before every start).
# The first time, or when the processor, the graphics card or the memory changed, it prints what it found and what
# it picks for this PC; later starts print one line. It writes hardware.txt in the repository's folder (KEY=value),
# which play-foxhound.ps1 reads: its picks are the defaults, and what the F1 menu saved still goes over them.
# AFFINITY in it is the processor mask for `start /affinity` (all of this PC's threads; the launcher reads it).
param([switch]$Again)
$repo = Split-Path $PSScriptRoot -Parent
$file = Join-Path $repo 'hardware.txt'

function Get-Cim($class) { try { @(Get-CimInstance $class -ErrorAction Stop) } catch { @() } }

$cpu = Get-Cim Win32_Processor | Select-Object -First 1
$cpuName = if ($cpu) { ($cpu.Name -replace '\s+', ' ').Trim() } else { 'unknown processor' }
$threads = [Environment]::ProcessorCount
$cores = if ($cpu) { [int](Get-Cim Win32_Processor | Measure-Object NumberOfCores -Sum).Sum } else { 0 }
$ramGB = [math]::Round(([double](Get-Cim Win32_ComputerSystem | Select-Object -First 1).TotalPhysicalMemory) / 1GB)

# The graphics card with the most memory (the registry has the 64-bit size; Win32_VideoController stops at 4 GB).
$gpuName = 'unknown graphics card'; $vramGB = 0
try {
    Get-ChildItem 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}' -ErrorAction Stop |
        ForEach-Object {
            $p = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
            $m = $p.'HardwareInformation.qwMemorySize'
            if ($m -and [math]::Round([double]$m / 1GB) -gt $vramGB) { $vramGB = [math]::Round([double]$m / 1GB); $gpuName = [string]$p.DriverDesc }
        }
} catch {}
if ($vramGB -eq 0) {
    $vc = Get-Cim Win32_VideoController | Sort-Object AdapterRAM -Descending | Select-Object -First 1
    if ($vc) { $gpuName = $vc.Name; $vramGB = [math]::Round([double]$vc.AdapterRAM / 1GB) }
}
$hags = try { (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers' -Name HwSchMode -ErrorAction Stop).HwSchMode -eq 2 } catch { $false }

# Picks.
$nvidia = $gpuName -match 'NVIDIA'
$rtx = $nvidia -and $gpuName -match 'RTX'
$series = if ($gpuName -match 'RTX\s*(\d)(\d)(\d)0') { [int]$Matches[1] } else { 0 }       # 2, 3, 4, 5
$tier = if ($gpuName -match 'RTX\s*\d\d?(\d)0') { [int]$Matches[1] } else { 0 }           # 5 (x050) to 9 (x090)
$laptop = $gpuName -match 'Laptop|Mobile|Max-Q'
$dlss = if (-not $rtx) { 'off' } elseif ($tier -ge 8 -and -not $laptop) { 'quality' } elseif ($tier -ge 7) { 'balanced' } else { 'performance' }
$frameGen = $rtx -and $series -ge 4
$memory = if (($ramGB -gt 0 -and $ramGB -lt 24) -or ($vramGB -gt 0 -and $vramGB -lt 10)) { 'low' } else { 'normal' }
$mask = if ($threads -ge 64) { 'FFFFFFFFFFFFFFFF' } else { '{0:X}' -f ([uint64]([math]::Pow(2, $threads)) - 1) }

$now = [ordered]@{
    CPU = $cpuName; THREADS = "$threads"; CORES = "$cores"; RAM_GB = "$ramGB"; GPU = $gpuName; VRAM_GB = "$vramGB"
    HAGS = "$hags"; DLSS = $dlss; FRAMEGEN = "$frameGen"; MEMORY = $memory; AFFINITY = $mask
}
$before = @{}
if (Test-Path -LiteralPath $file) {
    foreach ($line in Get-Content -LiteralPath $file) { if ($line -match '^([A-Z_]+)=(.*)$') { $before[$Matches[1]] = $Matches[2] } }
}
$changed = $Again -or ('CPU', 'GPU', 'RAM_GB', 'VRAM_GB' | Where-Object { $before[$_] -ne $now[$_] })
$now.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" } | Set-Content -LiteralPath $file -Encoding ASCII

if ($changed) {
    Write-Host ''
    Write-Host '  Hardware scan (first start on this PC, or the hardware changed)' -ForegroundColor Magenta
    Write-Host '  ---------------------------------------------------------------' -ForegroundColor DarkMagenta
    Write-Host '  Processor      ' -NoNewline -ForegroundColor Gray; Write-Host "$cpuName ($cores cores, $threads threads)" -ForegroundColor Cyan
    Write-Host '  Memory         ' -NoNewline -ForegroundColor Gray; Write-Host "$ramGB GB" -ForegroundColor Cyan
    Write-Host '  Graphics card  ' -NoNewline -ForegroundColor Gray; Write-Host "$gpuName ($vramGB GB)" -ForegroundColor Cyan
    Write-Host '  GPU scheduling ' -NoNewline -ForegroundColor Gray
    if ($hags) { Write-Host 'on' -ForegroundColor Green } else { Write-Host 'off (frame generation needs it: Windows Settings > Display > Graphics)' -ForegroundColor Yellow }
    Write-Host ''
    Write-Host '  Picked for this PC (the F1 menu can change each of them):' -ForegroundColor Magenta
    Write-Host '    DLSS             ' -NoNewline -ForegroundColor Gray; Write-Host $dlss.ToUpper() -ForegroundColor Green
    Write-Host '    Frame generation ' -NoNewline -ForegroundColor Gray
    if ($frameGen) { Write-Host 'available (RTX 40 or later)' -ForegroundColor Green } else { Write-Host 'not available on this card' -ForegroundColor Yellow }
    Write-Host '    Memory profile   ' -NoNewline -ForegroundColor Gray; Write-Host $memory.ToUpper() -ForegroundColor Green
    Write-Host '    Processor        ' -NoNewline -ForegroundColor Gray; Write-Host "all $threads threads" -ForegroundColor Green
    Write-Host ''
} else {
    Write-Host '  This PC: ' -NoNewline -ForegroundColor Gray
    Write-Host "$cpuName, $ramGB GB, $gpuName $vramGB GB" -ForegroundColor Cyan
}
