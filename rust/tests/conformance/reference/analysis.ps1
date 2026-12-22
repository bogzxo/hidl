# WP-3.4 local Windows runner. Without -Measure this validates the
# prebuilt worker and rehearses the queries without reading any latency.
param(
    [Parameter(Mandatory=$true)][string]$Artifacts,
    [Parameter(Mandatory=$true)][string]$Worker,
    [Parameter(Mandatory=$true)][string]$Corpus,
    [Parameter(Mandatory=$true)][string]$Digest,
    [switch]$Measure, [DateTimeOffset]$Begin, [DateTimeOffset]$End
)
$ErrorActionPreference='Stop'
$Worker=(Resolve-Path -LiteralPath $Worker).Path
$Corpus=(Resolve-Path -LiteralPath $Corpus).Path
$root=(New-Item -ItemType Directory -Path (Join-Path $Artifacts ("queries-"+(Get-Date -Format yyyyMMdd-HHmmss)))).FullName
$root
function Write-Evidence([string]$line){$line | Out-File "$root/metadata.txt" -Append -Encoding UTF8;Write-Host $line}
function Test-Inputs {
    if((Get-FileHash $Worker).Hash -ne $Digest){throw "Worker changed"}
    if((Get-FileHash 'tests/conformance/results/migration-windows-x64.tsv').Hash -ne '3BBF063489EC7B1533D660F670DD7F902FD79E2C76F94242B9F8D914F4B727CC'){throw 'Corpus manifest changed'}
}
Test-Inputs
Write-Evidence "Worker $Worker $Digest"
Write-Evidence "Analysis source $((Get-FileHash 'tests/conformance/examples/analysis.rs').Hash), controller $((Get-FileHash $PSCommandPath).Hash)"
$topology=@'
# Windows x64, one processor group. Return only genuine two-thread cores.
import ctypes as ct
import struct
import json

library = ct.WinDLL("kernel32", use_last_error=True)
read = library.GetLogicalProcessorInformationEx
read.argtypes = [ct.c_int, ct.c_void_p, ct.POINTER(ct.c_uint32)]
read.restype = ct.c_int
size = ct.c_uint32()
if ct.sizeof(ct.c_void_p) != 8 or read(0, None, ct.byref(size)) or ct.get_last_error() != 122:
    raise ct.WinError(ct.get_last_error())
data = ct.create_string_buffer(size.value)
if not read(0, data, ct.byref(size)):
    raise ct.WinError(ct.get_last_error())
cursor = seen = 0
cores = []
while cursor < size.value:
    relation, length = struct.unpack_from("<II", data, cursor)
    if relation != 0 or length < 48 or cursor + length > size.value:
        raise ValueError("unsupported topology")
    count, mask, group = struct.unpack_from("<HQH", data, cursor + 30)
    if count != 1 or group or mask & seen or mask.bit_count() != 2:
        raise ValueError("requires nonoverlapping single-group SMT pairs")
    seen |= mask
    cores.append([i for i in range(64) if (mask >> i) & 1])
    cursor += length
if not cores or seen != (1 << (2 * len(cores))) - 1:
    raise ValueError("missing processor")
print(json.dumps(cores))
'@ | python -
if($LASTEXITCODE){throw 'Topology unavailable'}
$cores=ConvertFrom-Json $topology
$logical=[Environment]::ProcessorCount
if($cores.Count*2 -ne $logical){throw 'Incomplete core list'}
Write-Evidence "Host $((Get-CimInstance Win32_Processor).Name), SMT $topology"

function Select-Processor($sample){
    $ranked=foreach($pair in $cores){
        $a,$b=$pair
        $first,$second=if($sample.Load[$a] -le $sample.Load[$b]){$a,$b}else{$b,$a}
        [PSCustomObject]@{Primary=$first;Sibling=$second;Max=$sample.Load[$second];Min=$sample.Load[$first]}
    }
    return $ranked | Sort-Object Max,Min,Primary | Select-Object -First 1
}
function Read-Cpu {
    foreach($meter in $meters){ $meter.NextValue() }
}

$meters=@(foreach($idKey in (@(0..($logical-1))+@('_Total'))){
    New-Object System.Diagnostics.PerformanceCounter("Processor","% Processor Time","$idKey")
})
function Save-Apps {
    $state=@{}
    foreach($proc in Get-Process){
        if($null -ne $proc.CPU){
            $state[$proc.Id]=@($proc.ProcessName,$proc.CPU,$proc.StartTime)
        }
    }
    return $state
}
function Open-Window {
    $script:initial=Save-Apps
    $null=Read-Cpu
    $script:watch=[Diagnostics.Stopwatch]::StartNew()
}
function Close-Window($label,$workerId=0) {
    $loads=@(Read-Cpu)
    $seconds=$watch.Elapsed.TotalSeconds
    $after=Save-Apps
    if($loads.Length -ne ($logical+1) -or @($loads|Where-Object { $_ -lt 0 -or $_ -gt 100 -or [double]::IsNaN($_)}).Count){throw 'Invalid CPU counters'}
    $report=foreach($key in $after.Keys){
        $name,$cpu,$creation=$after[$key]
        $old=if($initial.ContainsKey($key) -and $initial[$key][0] -eq $name -and $initial[$key][2] -eq $creation){$initial[$key][1]}else{0}
        $pct=100*($cpu-$old)/$seconds
        if($key -eq $workerId -or $pct -le 0){continue}
        $build=$name -match '^(rustc|rustdoc|rustfmt|miri|cl|lld-link|link|MSBuild|VBCSCompiler|find|rg|cargo|clang.*|gpu[-_].*|gallery.*|shadertest.*|dxc|cmake|ninja|winit[-_].*|.*[-_]test.*|.*[-_]tests.*|scan.*)$'
        [PSCustomObject]@{Process=$name;Id=$key;Started=$creation;PercentCore=$pct;Build=$build}
    }
    $report|Sort-Object PercentCore -Descending|Export-Csv -NoTypeInformation -Encoding UTF8 "$root/$label.csv"
    $busy=@($report|Where-Object Build)
    $heavy=@($report|Where-Object {$_.PercentCore -ge 50})
    $category=if($busy.Count -or $loads[-1] -ge 60){'excluded'}elseif($loads[-1] -lt 15 -and !$heavy.Count){'idle'}else{'background'}
    $numbers=($loads|ForEach-Object {$_.ToString('R',[cultureinfo]::InvariantCulture)}) -join ([char]9)
    Write-Evidence "$label $([DateTimeOffset]::Now.ToString('o')) seconds $seconds category $category CPU total last $numbers builds $($busy.Process -join ',') heavy $($heavy.Process -join ',')"
    return [PSCustomObject]@{Load=$loads;Class=$category;Seconds=$seconds;Busy=$busy.Count;Heavy=$heavy.Count}
}
function Check-Evidence($path,$timed) {
    $raw=Get-Content -Encoding UTF8 $path
    $expected=if($timed){3779}else{3776}
    if($raw.Count -ne $expected){throw "Wrong record count $($raw.Count)"}
    Write-Evidence $raw[0]
    $pass=$true
    foreach($group in 'cold','warm','edit','restore'){
        $n=@{cold=74;warm=2960;edit=370;restore=370}[$group]
        $observations=@($raw|Where-Object {$_.StartsWith($group+[char]9)})
        if($observations.Count -ne $n){throw "Incomplete $group"}
        $values=for($i=0;$i -lt $n;$i++){
            $fields=$observations[$i].Split([char]9)
            if($fields.Count -ne 16 -or $fields[1] -cne [string]$i){throw "Corrupt $group record"}
            if($timed -and $group -ne 'restore'){
                if($fields[8] -notmatch '^[0-9]+$'){throw "Invalid duration"}
                [long]$fields[8]
            }elseif($fields[8] -ne '-'){throw "Unexpected timer"}
        }
        if($timed -and $group -ne 'restore'){
            $p95=(@($values|Sort-Object))[[math]::Ceiling($n*0.95)-1]
            $line="$group $n samples p95 $p95 ns"
            if($line -notin $raw){throw "Invalid p95"}
            Write-Evidence $line
            if($p95 -ge 50000000){$pass=$false}
        }
    }
    return $pass
}
$path="$root/analysis.tsv"
if(!$Measure){
    & $Worker $Corpus --audit | Out-File $path -Encoding UTF8
    if($LASTEXITCODE){throw 'Untimed audit failed'}
    $null=Check-Evidence $path $false
    Write-Evidence 'Untimed audit complete'
    exit 0
}
if(!$Begin -or !$End -or [DateTimeOffset]::Now -lt $Begin -or [DateTimeOffset]::Now.AddSeconds(50) -ge $End){throw 'Missing or insufficient approved window'}
Open-Window
Start-Sleep -Seconds 5
$pre=Close-Window preflight
$core=Select-Processor $pre
Write-Evidence "Primary $($core.Primary), sibling $($core.Sibling), class $($pre.Class)"
if($pre.Class -eq 'excluded' -or $core.Max -ge 40){Write-Evidence 'Rejected preflight';exit 3}
$start=New-Object System.Diagnostics.ProcessStartInfo
$start.FileName=$Worker
$start.Arguments='"'+$Corpus+'" --controlled'
$start.RedirectStandardOutput=$true
$start.RedirectStandardInput=$true
$start.UseShellExecute=$false
$start.CreateNoWindow=$true
$p=[Diagnostics.Process]::Start($start)
try {
    if($p.StandardOutput.ReadLine() -cne 'ready'){throw 'Worker not ready'}
    $mask=[long]1 -shl $core.Primary
    $p.ProcessorAffinity=[IntPtr]$mask
    $p.Refresh()
    if($p.ProcessorAffinity.ToInt64() -ne $mask){throw 'Affinity failed'}
    Write-Evidence "Worker $($p.Id) pinned before queries, starting $([DateTimeOffset]::Now.ToString('o'))"
    Open-Window
    $before=$p.TotalProcessorTime.TotalSeconds
    $p.StandardInput.WriteLine('go')
    $reply=$p.StandardOutput.ReadLine()
    $cpu=$p.TotalProcessorTime.TotalSeconds-$before
    $during=Close-Window running $p.Id
    if($reply -cne 'done'){throw 'Worker did not finish'}
    $p.StandardInput.WriteLine('export')
    $p.StandardOutput.ReadToEnd()|Out-File -NoNewline $path -Encoding UTF8
    if(!$p.WaitForExit(10000) -or $p.ExitCode){throw 'Worker failed'}
} finally {
    $p.StandardInput.Close()
    $p.Dispose()
}
Open-Window
Start-Sleep -Seconds 5
$post=Close-Window postflight
Test-Inputs
$pass=Check-Evidence $path $true
$occupancy=100*$cpu/$during.Seconds
$margin=100*0.03125/$during.Seconds
$residual=$during.Load[$core.Primary]-$occupancy
Write-Evidence "Worker CPU seconds $cpu percent $occupancy, two-quanta allowance $margin, primary residual $residual, sibling $($during.Load[$core.Sibling])"
if($post.Class -ne $pre.Class -or $post.Load[$core.Primary] -ge 40 -or $post.Load[$core.Sibling] -ge 40 -or
   $during.Class -eq 'excluded' -or ($pre.Class -eq 'idle' -and $during.Heavy) -or $during.Load[$core.Sibling] -ge 40 -or
   $occupancy+$margin -lt 80 -or $residual -gt 10+$margin -or [DateTimeOffset]::Now -ge $End){
    Write-Evidence 'Inconclusive. Retain all observations.'
    exit 3
}
Write-Evidence "Class $($pre.Class) all p95 below 50 ms $pass. Review telemetry and external interference before acceptance."
if(!$pass){exit 2}
