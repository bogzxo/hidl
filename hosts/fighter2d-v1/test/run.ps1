# Run the offscreen gameplay comparison from a fresh scratch directory.
param(
    [Parameter(Mandatory)][string]$Fighter,
    [Parameter(Mandatory)][string]$EngineRefs,
    [Parameter(Mandatory)][string]$Scratch,
    [switch]$Player,
    [switch]$Horizon,
    [switch]$Reload
)
$ErrorActionPreference = 'Stop'
$Scratch = [IO.Path]::GetFullPath($Scratch)
$hostRoot = Split-Path -Parent $PSScriptRoot
if ($Horizon -and !$Player) { throw 'The Horizon comparison needs -Player' }
if ($Reload -and !$Player) { throw 'The reload comparison needs -Player' }
$dotnet = (Get-Command dotnet -CommandType Application | Select-Object -First 1).Source
& "$PSScriptRoot/prepare.ps1" -Fighter $Fighter -EngineRefs $EngineRefs -Scratch $Scratch -Player:$Player
$null = New-Item -ItemType Directory -Path "$Scratch/isolated"

function Test-BuildMemory {
    $os = Get-CimInstance Win32_OperatingSystem
    if ($os.FreePhysicalMemory -lt 4194304 -or $os.FreeVirtualMemory -lt 4194304) {
        throw 'Less than 4 GiB available memory'
    }
}

function Invoke-CheckProcess([string]$exe, [string]$arguments, [string]$dir, [string]$name, [int]$seconds) {
    $start = New-Object Diagnostics.ProcessStartInfo
    $start.FileName = $exe
    $start.Arguments = $arguments
    $start.WorkingDirectory = $dir
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WindowStyle = 'Hidden'
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $envs = $start.EnvironmentVariables
    $envs.Clear()
    $envs['PATH'] = (Split-Path $dotnet -Parent) + ';' + $env:SystemRoot + '\System32'
    $envs['DOTNET_ROOT'] = Split-Path $dotnet -Parent
    $envs['SystemRoot'] = $env:SystemRoot
    $envs['WINDIR'] = $env:WINDIR
    foreach ($key in 'ProgramFiles','ProgramFiles(x86)','ProgramW6432','SystemDrive','ComSpec') {
        $envs[$key] = [Environment]::GetEnvironmentVariable($key)
    }
    $envs['ProgramData'] = "$Scratch/isolated"
    foreach ($key in 'USERPROFILE','APPDATA','LOCALAPPDATA','TEMP','TMP') { $envs[$key] = "$Scratch/isolated" }
    $envs['DOTNET_CLI_HOME'] = "$Scratch/dotnet-home"
    $envs['NUGET_PACKAGES'] = "$Scratch/packages"
    $envs['DOTNET_CLI_TELEMETRY_OPTOUT'] = '1'
    $envs['DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE'] = '1'
    $envs['DOTNET_CLI_DO_NOT_USE_MSBUILD_SERVER'] = '1'
    $envs['DOTNET_GENERATE_ASPNET_CERTIFICATE'] = 'false'
    $envs['DOTNET_ADD_GLOBAL_TOOLS_TO_PATH'] = 'false'
    $envs['DOTNET_EnableDiagnostics'] = '0'
    $envs['DOTNET_PROCESSOR_COUNT'] = '2'
    $envs['DOTNET_NOLOGO'] = '1'
    $process = [Diagnostics.Process]::Start($start)
    try {
        $out = $process.StandardOutput.ReadToEndAsync()
        $err = $process.StandardError.ReadToEndAsync()
        if (!$process.WaitForExit($seconds * 1000)) {
            $process.Kill()
            throw "Timeout during $name"
        }
        [IO.File]::WriteAllText("$Scratch/$name.out", $out.Result)
        [IO.File]::WriteAllText("$Scratch/$name.err", $err.Result)
        if ($process.ExitCode -ne 0) { throw "$name failed, see $Scratch/$name.out and .err" }
    } finally { $process.Dispose() }
}

foreach ($variant in 'baseline','bridge') {
    Test-BuildMemory
    Invoke-CheckProcess $dotnet "build $variant/Driver/Driver.csproj --disable-build-servers --configfile NuGet.Config -m:1 -p:UseSharedCompilation=false -p:NuGetAudit=false -p:ImportDirectoryBuildProps=false -p:ImportDirectoryBuildTargets=false" $Scratch "build-$variant" 90
}
Test-BuildMemory
$env:CARGO_BUILD_JOBS = '2'
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_TARGET_DIR = "$Scratch/target"
$runner = if ($Horizon) { 'fighter' } else { 'observe' }
if ($Horizon) { $hostRoot = Join-Path $hostRoot '../horizon-v1' }
& cargo build --locked --offline --manifest-path "$hostRoot/Cargo.toml" --example $runner
if ($LASTEXITCODE) { throw 'Rust observer build failed' }
Invoke-CheckProcess $dotnet 'Driver/bin/Debug/net11.0/Fighter2D.Tests.dll' "$Scratch/baseline" 'baseline-run1' 25
Invoke-CheckProcess "$Scratch/target/debug/examples/$runner.exe" '' $Scratch 'v1-run1' 35
Get-Content "$Scratch/v1-run1.out" -Tail 1
if ($Reload) {
    Invoke-CheckProcess "$Scratch/target/debug/examples/$runner.exe" '--reload' $Scratch 'reload-run1' 35
    Get-Content "$Scratch/reload-run1.out" -Tail 1
}
