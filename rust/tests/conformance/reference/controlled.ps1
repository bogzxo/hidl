# Standalone Windows PowerShell coordinator for prebuilt, hash-pinned workers.
# From hidl/rust, use a dedicated external directory with both binaries.
param(
    [Parameter(Mandatory=$true)][string]$Artifacts,
    [Parameter(Mandatory=$true)][string]$FirstBuild,
    [Parameter(Mandatory=$true)][string]$Candidate,
    [switch]$Measure, [DateTimeOffset]$Begin, [DateTimeOffset]$End
)
$ErrorActionPreference='Stop'
$Artifacts=(Resolve-Path -LiteralPath $Artifacts).Path
$env:CARGO_TARGET_DIR=(Resolve-Path -LiteralPath $Candidate).Path
$rust=(Get-Location).Path
$mode=if($Measure){'balanced'}else{'metadata'}
$root=(New-Item -ItemType Directory -Path (Join-Path $Artifacts ("$mode-"+(Get-Date -Format yyyyMMdd-HHmmss)))).FullName
$root
$meta="$root/metadata.txt"
function Write-Evidence([string]$line){$line | Out-File $meta -Append -Encoding UTF8;Write-Host $line}
function Save-CpuState {
    $snapshot=@{}
    foreach ($p in Get-Process){
        if ($null -ne $p.CPU) { $snapshot[$p.Id]=@($p.ProcessName,$p.CPU) }
    }
    return $snapshot
}

$checks=@{
    'tests/conformance/reference/paired_stats.rs'='C689B540041AD87ABAF3A2B5C6A6F8D866FF6CC7DB11F102C13AEE74605B3389'
    'tests/conformance/results/vm-windows-x64.tsv'='352C28781FBF4FE92493E13495E1A3643079BD07BE1B771E171F5D81F8C0F38F'
    "$FirstBuild/release/examples/fighter.exe"='39C693AF1FFFBF589054D79203E2D99346A26B4B0E43C618755E70CD5FBAC64D'
    "$env:CARGO_TARGET_DIR/release/hidl-conformance.exe"='A66632CA91A14C207122502CFD77876F24A14D73E7E84BB36894CEC1C8101EEE'
    'Cargo.lock'='0EAE18730F5983AA88F2A7453B3A675981101C84E04548084EED50242520EF76'
    'target/fighter/bin/Release/net11.0/Reference.deps.json'='E1E3BB1CE4F2376489EF511E04381D42DAA63AC98A38B6DFC9AF6A6DFCC97A5A'
    'target/fighter/bin/Release/net11.0/Reference.runtimeconfig.json'='9CE6C442A504666E42D0B799977805FC1AC10A86F2CDF2FDA96A94A7B071C0CB'
    'tests/conformance/reference/compare.ps1'='9F8C62FF014378A759197B4AB186C2A0F912A7C8D7A60E7DDA8FDE94A0AE3670'
    "$env:CARGO_TARGET_DIR/release/examples/fighter.exe"='BDBD06C447DD5AB4101CCBC88A8AE0DF71D5AB3F2A0524FE8E40D14BF4EB15C5'
    'target/fighter/bin/Release/net11.0/Reference.dll'='5F0C0AF4932448C52F2002AAAFFF24672EDDE484CC101AFEC821345988C1ACC0'
    'tests/conformance/examples/fighter.rs'='BA356AF838119A0FC8FE7CAC77EF324B810EFC148E00BDA7EBC0C3E33E1B5A59'
    'tests/conformance/reference/paired.ps1'='7B8728DCFAE313B374D1DD92E43780A05C0C7C1671C54F0BB644DA4C20007F5C'
    'target/fighter/workload.hor'='494751D529F683BEC18A46E28F182A45443D873EA2D78993CE15DB07A8B8B2C7'
    'target/fighter/Masher.bin'='F77C86BDB895985F4E3710749F63BE38245AFABED6CCC3A498BE5609658DFB8F'
    'target/fighter/Jumper.bin'='09BE13B879D69815C986C87234FDDC24680D923FEF6F2842AC30FDBCAB528217'
    'target/fighter/Turtle.bin'='AA4C408D7C90B01EE398BB16C9A702C1696683E6E3321766EEE959EE69BBA336'
    'target/fighter/Runner.bin'='2A3E984262825D93D23912561735A6363224E14959C1CA6700B24201A52716B2'
}

function Test-FighterInputs {
    foreach($pair in $checks.GetEnumerator()){
        $src=$pair.Key
        if(![IO.Path]::IsPathRooted($src)){$src=Join-Path $rust $src}
        if((Get-FileHash -LiteralPath $src).Hash -ne $pair.Value){throw "Hash mismatch $src"}
        if($pair.Key.StartsWith('target/')){
            $copy=Join-Path $root $pair.Key
            if((Get-FileHash -LiteralPath $copy).Hash -ne $pair.Value){throw "Hash mismatch $copy"}
        }
    }
}
function Test-Interval($min){
    $now=[DateTimeOffset]::Now
    return ($now -ge $begin -and $now.AddSeconds($min) -lt $end)
}

function Start-ComparisonProcess($binary,$arguments,$path){
    $start=New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName=$binary
    $start.WorkingDirectory=$path
    $start.Arguments=$arguments
    $start.RedirectStandardOutput=$true
    $start.RedirectStandardInput=$true
    $start.UseShellExecute=$false
    $start.CreateNoWindow=$true
    $p=[Diagnostics.Process]::Start($start)
    try {
        if($p.StandardOutput.ReadLine() -cne 'ready'){throw "start failed $binary"}
        $p.ProcessorAffinity=[IntPtr]$mask
        $p.Refresh()
        if($p.ProcessorAffinity.ToInt64() -ne $mask){throw "affinity failed $binary"}
        Write-Evidence "Worker $binary id $($p.Id) pinned to mask $mask before warmup"
        return $p
    } catch {
        $p.StandardInput.Close()
        throw
    }
}
function Invoke-Launch([int]$set,[int]$launch) {
    $cs=$null
    $vm=$null
    try {
        $cs=Start-ComparisonProcess (Get-Command dotnet.exe).Source 'bin/Release/net11.0/Reference.dll --paired' "$root/target/fighter"
        $vm=Start-ComparisonProcess "$env:CARGO_TARGET_DIR/release/examples/fighter.exe" '--paired' $root
        foreach($round in 0..75){
            $sample=$round%19-10
            $behavior=$names[[math]::Floor($round/19)]
            $csFirst=($round%4 -in 0,3) -eq ($launch%2 -eq 1)
            $order=if($csFirst){'cs','vm'}else{'vm','cs'}
            foreach($tier in $order){
                $p=if($tier -eq 'cs'){$cs}else{$vm}
                # Both workers block on go. Read the result before asking for
                # the next ready. No process refresh or logging in that interval.
                $before=$p.TotalProcessorTime.Ticks
                $p.StandardInput.WriteLine('go')
                $line=$p.StandardOutput.ReadLine()
                $after=$p.TotalProcessorTime.Ticks
                $prefix=@($set,$launch,$round,$tier,$before,$after) -join [char]9
                $raw.WriteLine($prefix+[char]9+[string]$line)
                if($null -eq $before -or $null -eq $after -or $after -lt $before){throw 'CPU observation missing or regressed'}
                if($sample -lt 0){
                    if($line -cne 'ready'){throw "unexpected warm-up response $line"}
                    $result=@($behavior,$sample,'-') -join [char]9
                } else {
                    if(!$line){throw 'missing worker response'}
                    $parts=$line.Split([char]9)
                    if($parts.Count -ne 3 -or $parts[0] -cne $behavior -or $parts[1] -cne [string]$sample -or $parts[2] -notmatch '^[0-9]+[.][0-9]{3}$' -or [double]$parts[2] -le 0){throw "invalid worker response $line"}
                    $result=$line
                }
                $controls.WriteLine($prefix+[char]9+$result)
                if($sample -ge 0 -and $round -lt 75 -and $p.StandardOutput.ReadLine() -cne 'ready'){
                    throw "missing ready $tier $round"
                }
            }
        }
        foreach($p in @($cs,$vm)){
            $p.WaitForExit()
            Write-Evidence "Worker $($p.Id) exit $($p.ExitCode), CPU ticks $($p.TotalProcessorTime.Ticks)"
            if($p.ExitCode -ne 0 -or $null -ne $p.StandardOutput.ReadLine()){throw 'worker error or extra output'}
        }
    } finally {
        foreach($p in @($cs,$vm)){if($null -ne $p){$p.StandardInput.Close();$p.Dispose()}}
    }
}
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
function Open-Sample {
    $script:initial=Save-CpuState
    $null=Read-Cpu
    $script:watch=[Diagnostics.Stopwatch]::StartNew()
}

function Close-Sample($label){
    $usage=@(Read-Cpu)
    $seconds=$watch.Elapsed.TotalSeconds
    $final=Save-CpuState
    if($usage.Count -ne ($logical+1) -or @($usage|Where-Object {$_ -lt 0 -or $_ -gt 100 -or [double]::IsNaN($_)}).Count){throw 'Invalid CPU sample'}
    $cpuByName=@{}
    foreach($idKey in $final.Keys){
        $name=$final[$idKey][0]
        $previous=if($initial.ContainsKey($idKey) -and $initial[$idKey][0] -eq $name){$initial[$idKey][1]}else{0}
        $pct=100*($final[$idKey][1]-$previous)/$seconds
        if($pct -gt 0){$cpuByName[$name]+=$pct}
    }
    $report=foreach($name in $cpuByName.Keys){
        $pct=$cpuByName[$name]
        $block=$pct -ge 100 -or ($name -match '^(rustc|rustdoc|rustfmt|miri|cl|lld-link|link|MSBuild|VBCSCompiler|find|rg|cargo|clang.*|gpu[-_].*|gallery.*|shadertest.*|dxc|cmake|ninja|winit[-_].*|.*[-_]test.*|.*[-_]tests.*|scan.*)$')
        [PSCustomObject]@{Application=$name;PercentCore=$pct;Busy=$block}
    }
    $busy=@($report|Where-Object Busy)
    $report | Sort-Object PercentCore -Descending | Export-Csv -NoTypeInformation -Encoding UTF8 "$root/$label.csv"
    $numbers=($usage|ForEach-Object {$_.ToString('R',[cultureinfo]::InvariantCulture)}) -join ([char]9)
    (@($label,[DateTimeOffset]::Now.ToString('o'),$seconds.ToString('R',[cultureinfo]::InvariantCulture),$numbers) -join [char]9) | Out-File "$root/cpu.tsv" -Encoding ascii -Append
    Write-Evidence "$label $([DateTimeOffset]::Now.ToString('o')) seconds $seconds, total $($usage[-1]), application blockers $($busy.Application -join ',')"
    return [PSCustomObject]@{Load=$usage;Ok=($busy.Count -eq 0 -and $usage[-1] -lt 60)}
}
function Test-Noise($sample,[bool]$WorkersRunning){
    $primary=$sample.Load[$core.Primary]
    $sibling=$sample.Load[$core.Sibling]
    Write-Evidence "Primary $primary%, sibling $sibling%"
    return $sample.Ok -and $sibling -lt 40 -and ($WorkersRunning -or $primary -lt 40)
}
function Test-VM {
    $observed=& "$env:CARGO_TARGET_DIR/release/hidl-conformance.exe" --raw
    if($LASTEXITCODE){throw "staged conformance failed"}
    $expected=Get-Content -Encoding UTF8 "$rust/tests/conformance/results/vm-windows-x64.tsv"
    if($observed.Count -ne 88 -or ($observed -join [char]10) -cne ($expected -join [char]10)){throw "staged conformance mismatch"}
    Write-Evidence "Staged conformance exact, all 87 profile outcomes"
}
$null=New-Item -ItemType Directory -Force -Path "$root/target/fighter/bin/Release/net11.0"
foreach($pair in $checks.GetEnumerator()){
    if($pair.Key.StartsWith('target/')){Copy-Item -LiteralPath $pair.Key -Destination (Join-Path $root $pair.Key)}
    Write-Evidence "$($pair.Key) $($pair.Value)"
}
Test-FighterInputs

Write-Evidence "Controller SHA256 $((Get-FileHash $PSCommandPath).Hash), scorer SHA256 $((Get-FileHash "$Artifacts/paired-stats.exe").Hash)"
# The only OS topology query. No assumptions about logical numbering.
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
$names=@('Masher','Jumper','Turtle','Runner')
$meters=@(foreach($idKey in (@(0..($logical-1))+@('_Total'))){
    New-Object System.Diagnostics.PerformanceCounter("Processor","% Processor Time","$idKey")
})

(@('period','end','seconds')+@(0..($logical-1))+@('total')) -join [char]9 | Out-File "$root/cpu.tsv" -Encoding ascii
if(!$Measure){
    $null=Read-Cpu
    Write-Evidence "Metadata only. No worker launched."
    exit 0
}
if(!$Begin -or !$End -or $End -le $Begin){throw 'Missing approved slot'}
$delay=($Begin-[DateTimeOffset]::Now).TotalMilliseconds
if($delay -gt 0){Start-Sleep -Milliseconds ([int]$delay+100)}
if(!(Test-Interval 225)){throw 'Insufficient slot'}
Write-Evidence "Preflight $([DateTimeOffset]::Now.ToString('o'))"
Open-Sample
Start-Sleep -Seconds 10
$pre=Close-Sample preflight
$core=Select-Processor $pre
$mask=[long]1 -shl $core.Primary
Write-Evidence "Fixed CPU $($core.Primary) sibling $($core.Sibling) mask $mask"
if(!(Test-Noise $pre $false)){Write-Evidence 'Rejected preflight. No workers launched.';exit 3}
Test-FighterInputs
Test-VM
$raw=[IO.StreamWriter]::new("$root/raw.tsv",$false,[Text.Encoding]::ASCII)
$controls=[IO.StreamWriter]::new("$root/controls.tsv",$false,[Text.Encoding]::ASCII)
try {
    $raw.AutoFlush=$true
    $controls.AutoFlush=$true
    $raw.WriteLine(@('set','launch','round','tier','before100ns','after100ns','worker_response') -join [char]9)
    $controls.WriteLine(@('set','launch','round','tier','before100ns','after100ns','behavior','sample','ns') -join [char]9)
    foreach($set in 1..2){
        foreach($launch in 1..8){
            if(!(Test-Interval 32)){throw 'Inconclusive. Insufficient time, keeping all rows.'}
            Test-FighterInputs
            Write-Evidence "Start set $set launch $launch $([DateTimeOffset]::Now.ToString('o'))"
            Open-Sample
            try {
                Invoke-Launch $set $launch
            } finally {
                $during=Close-Sample "set-$set-launch-$launch"
            }
            Test-FighterInputs
            Write-Evidence "Set $set launch $launch complete with hashes intact"
            if(!(Test-Noise $during $true)){Write-Evidence 'Inconclusive due to load. Keeping all rows.';exit 3}
        }
    }
} finally {
    $raw.Dispose()
    $controls.Dispose()
}
Open-Sample
Start-Sleep -Seconds 10
$post=Close-Sample postflight
Test-FighterInputs
Test-VM
if(!(Test-Noise $post $false) -or !(Test-Interval 0)){Write-Evidence 'Postflight inconclusive. Keeping all rows.';exit 3}
& "$Artifacts/paired-stats.exe" "$root/controls.tsv" | Tee-Object -FilePath "$root/estimates.txt"
$outcome=$LASTEXITCODE
foreach($file in 'controls.tsv','raw.tsv','cpu.tsv','estimates.txt'){
    Write-Evidence "$file SHA256 $((Get-FileHash "$root/$file").Hash)"
}
Write-Evidence "Scoring exit $outcome. Confirm no external interference before acceptance."
exit $outcome
