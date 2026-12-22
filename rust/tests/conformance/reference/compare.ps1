# Run from the Rust workspace in a fresh PowerShell process.
$ErrorActionPreference = 'Stop'
$src = (Resolve-Path '../../Fighter2D/Assets/data/dummy_behaviours.hor').Path
$script = [IO.File]::ReadAllText($src).Replace("`r`n", "`n")
$sha = [Security.Cryptography.SHA256]::Create()
try {
    $bytes = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($script))
    $digest = [BitConverter]::ToString($bytes).Replace('-', '')
} finally { $sha.Dispose() }
if ($digest -ne 'E9A46AD2C687F79E85A3868AD3FDA3ACE609E0A3F3188FC44C1B0E8C62D1EF83') { throw 'Unexpected Fighter2D source revision' }
$inputText = $script.Replace('math.pick(["A", "B", "X", "Y"])', 'view.pick').Replace('math.abs(view.dx) > 0', 'view.dx != 0')
if ($inputText.Contains('math.')) { throw 'Unknown nondeterministic or external operation' }
$dir = (New-Item -ItemType Directory -Force target/fighter).FullName
[IO.File]::WriteAllText("$dir/workload.hor", $inputText, [Text.UTF8Encoding]::new($false))
Copy-Item "$PSScriptRoot/Reference.csproj.txt" "$dir/Reference.csproj"
Copy-Item "$PSScriptRoot/Program.cs.txt" "$dir/Program.cs.txt"
if (!$env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = (Resolve-Path target).Path }
$env:CARGO_PROFILE_RELEASE_LTO = 'thin'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
cargo build --locked --release -p hidl-conformance --example fighter
if ($LASTEXITCODE) { throw 'Rust build failed' }
dotnet build "$dir/Reference.csproj" -c Release -p:NuGetAudit=false -p:UseSharedCompilation=false
if ($LASTEXITCODE) { throw 'Reference build failed' }
Push-Location $dir
try {
    dotnet bin/Release/net11.0/Reference.dll
    if ($LASTEXITCODE) { throw 'Reference run failed' }
    $expected = @{
        Masher = 'F77C86BDB895985F4E3710749F63BE38245AFABED6CCC3A498BE5609658DFB8F'
        Jumper = '09BE13B879D69815C986C87234FDDC24680D923FEF6F2842AC30FDBCAB528217'
        Turtle = 'AA4C408D7C90B01EE398BB16C9A702C1696683E6E3321766EEE959EE69BBA336'
        Runner = '2A3E984262825D93D23912561735A6363224E14959C1CA6700B24201A52716B2'
    }
    foreach ($name in $expected.Keys) {
        if ((Get-FileHash "$name.bin").Hash -ne $expected[$name]) { throw "Trace mismatch for $name" }
    }
} finally { Pop-Location }
& "$PSScriptRoot/paired.ps1"

