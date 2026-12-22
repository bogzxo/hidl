# Generates isolated test builds. Never evaluates game project targets.
param(
    [Parameter(Mandatory)][string]$Fighter,
    [Parameter(Mandatory)][string]$Scratch,
    [Parameter(Mandatory)][string]$EngineRefs,
    [switch]$Player
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Fighter = (Resolve-Path -LiteralPath $Fighter).Path
$Scratch = [IO.Path]::GetFullPath($Scratch)
$tempRoot = [IO.Path]::GetFullPath($env:TEMP).TrimEnd('\') + '\'
if (!$Scratch.StartsWith($tempRoot, [StringComparison]::OrdinalIgnoreCase) -or
    !$Scratch.StartsWith('C:\') -or (Test-Path -LiteralPath $Scratch) -or
    (Split-Path $Scratch -Parent) -ne $tempRoot.TrimEnd('\')) { throw 'Use a fresh folder directly in C-drive TEMP' }
function Get-OrdinaryFile([string]$root, [string]$name) {
    $path = $root
    foreach ($component in @('') + ($name -split '/')) {
        if ($component -in @('.', '..') -or $component -match '[\\:]') { throw "Invalid path $name" }
        if ($component) { $path = Join-Path $path $component }
        if ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Link rejected $name"
        }
    }
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing file $name" }
    return $path
}
function Write-Source([string]$path, [string]$content) {
    [IO.File]::WriteAllText($path, $content, [Text.UTF8Encoding]::new($false))
}
$head = git -C $Fighter rev-parse HEAD
if ($LASTEXITCODE) { throw 'No game revision' }
$tracked = @(git -C $Fighter ls-files)
if ($LASTEXITCODE) { throw 'Missing tracked manifest' }
$extra = @('Native/FightBlueprint.cs','Native/FightComponents.cs','Native/GameScenes.cs',
  'Fighter2D.Tests/Support/SceneFight.cs','scenes.hor','Assets/scenes/practice-japan.scene.hor')
$game = @($tracked | Where-Object {
    $_ -cmatch '^(App|Arena|Audio|Content|Data|Effects|Fight|Fighters|HUD|Input|Match|Menus|Networking|Simulation)/[a-zA-Z0-9_/.-]+\.cs$' -and
    $_ -notin @('App/Program.cs','Content/PackedFiles.cs')
})
$files = $game + $extra + @(
    'Fighter2D.Tests/Support/TestFight.cs','Fighter2D.Tests/Support/ScriptedInput.cs',
    'Fighter2D.Tests/Support/FakeFighter.cs','Fighter2D.csproj',
    'Assets/sprites/characters/blocky/blocky.ase','Assets/maps/japan.tmx',
    'Assets/data/characters.hor','Assets/data/maps.hor','Assets/data/combat_rules.hor',
    'Assets/data/mechanics.hor','Assets/data/dummy_behaviours.hor','Assets/data/blocky_moves.hor',
    'Assets/data/hitboxes/blocky.hor','Assets/data/movement_moves.hor','Assets/data/fighting_moves.hor'
)
$libs = @('Horizon','Horizon.HIDL','Horizon.UI','SixLabors.ImageSharp','DotTiled',
    'RiptideNetworking','Silk.NET.Maths','Silk.NET.Core','Silk.NET.Vulkan','xunit.assert')
$null = New-Item -ItemType Directory -Path $Scratch
$manifest = @("revision $head", 'source is the current checkout including local changes')
foreach ($name in $files) {
    if ($name -cnotin $tracked -and $name -cnotin $extra) { throw "Not authorized $name" }
    $source = Get-OrdinaryFile $Fighter $name
    $hash = (Get-FileHash -LiteralPath $source).Hash
    $manifest += "$hash $name"
    foreach ($variant in 'baseline','bridge') {
        $dest = Join-Path "$Scratch/$variant" $name
        $null = New-Item -ItemType Directory -Force -Path (Split-Path $dest -Parent)
        Copy-Item -LiteralPath $source -Destination $dest
        if ((Get-FileHash -LiteralPath $dest).Hash -ne $hash) { throw 'Concurrent input change' }
    }
}
$null = New-Item -ItemType Directory -Path "$Scratch/refs"
$refs = foreach ($lib in $libs) {
    $path = if ($lib.StartsWith('Horizon')) {
        Get-OrdinaryFile $EngineRefs "$lib.dll"
    } else {
        Get-OrdinaryFile $Fighter "Fighter2D.Tests/bin/Debug/net11.0/$lib.dll"
    }
    Copy-Item -LiteralPath $path -Destination "$Scratch/refs/$lib.dll"
    $hash = (Get-FileHash -LiteralPath "$Scratch/refs/$lib.dll").Hash
    $manifest += "$hash refs/$lib.dll"
    '<Reference Include="' + $lib + '"><HintPath>..\..\refs\' + $lib + '.dll</HintPath></Reference>'
}
Write-Source "$Scratch/NuGet.Config" '<configuration><packageSources><clear/></packageSources></configuration>'
$settings = '<PropertyGroup><TargetFramework>net11.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings><Nullable>enable</Nullable><InvariantGlobalization>true</InvariantGlobalization><EnableDefaultCompileItems>false</EnableDefaultCompileItems></PropertyGroup>'
foreach ($variant in 'baseline','bridge') {
    $dir = "$Scratch/$variant"
    $null = New-Item -ItemType Directory -Path "$dir/Game","$dir/Driver"
    Write-Source "$dir/Game/Game.csproj" ('<Project Sdk="Microsoft.NET.Sdk">' + $settings +
        '<PropertyGroup><AssemblyName>Fighter2D.Game</AssemblyName></PropertyGroup><ItemGroup>' +
        '<Compile Include="../**/*.cs" Exclude="../Fighter2D.Tests/**;../Game/**;../Driver/**"/>' +
        '<InternalsVisibleTo Include="Fighter2D.Tests"/>' + ($refs -join '') + '</ItemGroup></Project>')
    Write-Source "$dir/Driver/Driver.csproj" ('<Project Sdk="Microsoft.NET.Sdk">' + $settings +
        '<PropertyGroup><AssemblyName>Fighter2D.Tests</AssemblyName><OutputType>Exe</OutputType></PropertyGroup><ItemGroup>' +
        '<Compile Include="../Fighter2D.Tests/Support/*.cs;Entry.cs"/><ProjectReference Include="../Game/Game.csproj"/>' +
        '<Using Include="Xunit"/><Using Include="Fighter2D.Simulation"/>' + ($refs -join '') + '</ItemGroup></Project>')
    Write-Source "$dir/Driver/Entry.cs" @'
using Fighter2D.Simulation.Dummy;
using Fighter2D.Tests.Support;
var fight = new SceneFight("practice-japan", f => new ApproachAndKick(f));
var controller = fight.Two.Controller;
var dummy = (DummyPlayerInput)controller.Input;
dummy.Script = DummyScript.LoadAll().Single(s => s.Name == "Turtle");
dummy.Mode = DummyMode.Script;
for (int i = 0; i < 120; ++i)
{
    if (fight.Frame(SceneFight.TICK) != 1 || controller.Tick != i+1) throw new Exception("unexpected tick");
    Console.WriteLine($"@tick {controller.Tick} {(int)controller.Inputs.At(controller.Tick)} {fight.Ticks[^1]}");
}
'@
    if ($Player) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'player.cs.in') -Destination "$dir/Driver/Entry.cs" -Force
    }
}
$path = "$Scratch/bridge/Simulation/Dummy/DummyScript.cs"
$cs = [IO.File]::ReadAllText($path)
$site = 'return ToButtons(_runtime.Invoke(_function, _arguments), view);'
if ($cs.IndexOf($site) -lt 0 -or $cs.IndexOf($site) -ne $cs.LastIndexOf($site)) { throw 'Invocation site changed' }
$bridge = @'
var them = view.Them;
            Console.WriteLine("@view " + System.Text.Json.JsonSerializer.Serialize(new {
                tick = _tick, distance = view.Distance, dx = view.ToOpponent.X, dy = view.ToOpponent.Y,
                in_range = view.InRange, can_reach = view.CanReach, grounded = view.Grounded,
                facing_away = view.FacingAway, in_control = controller.IsInControl,
                can_start_move = controller.CanStartMove, health = controller.Player.Health,
                meter = controller.Player.Meter, move = controller.CurrentMove.Id,
                them = new { health = them.Player.Health, meter = them.Player.Meter,
                    attacking = them.IsInStartup, recovering = them.IsRecovering,
                    in_hitstun = them.State.IsInHitstun, blocking = them.IsBlocking,
                    grounded = them.State.IsGrounded,
                    invulnerable = them.State.CurrentStatus == FighterStatus.Invulnerable,
                    move = them.CurrentMove.Id }
            }));
            Console.Out.Flush();
            var response = Console.In.ReadLineAsync().WaitAsync(TimeSpan.FromSeconds(10)).GetAwaiter().GetResult();
            if (response is null || response.Length > 4096) throw new Exception("invalid response");
            InputFlags held = InputFlags.None;
            foreach (string name in System.Text.Json.JsonSerializer.Deserialize<string[]>(response)!)
                held |= Button(name, view);
            return held;
'@
Write-Source $path ($cs.Replace($site,$bridge))
$manifest += "$((Get-FileHash -LiteralPath $path).Hash) bridge/Simulation/Dummy/DummyScript.cs"
Write-Source "$Scratch/inputs.txt" ($manifest -join [Environment]::NewLine)
Write-Output "$head, $($files.Count) inputs, $($libs.Count) references"
