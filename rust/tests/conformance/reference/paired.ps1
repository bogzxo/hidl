$ErrorActionPreference='Stop'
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
    if($p.StandardOutput.ReadLine() -ne 'ready'){throw "start failed $binary"}
    return $p
}
$dir=(Resolve-Path target/fighter).Path
$cs=Start-ComparisonProcess (Get-Command dotnet.exe).Source 'bin/Release/net11.0/Reference.dll --paired' $dir
$buildRoot=if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
$vm=Start-ComparisonProcess (Resolve-Path (Join-Path $buildRoot 'release/examples/fighter.exe')).Path '--paired' $PWD.Path
$rows=@()
try{
    foreach($i in 0..75){
        if($i%4 -in 0,3){$order=@('cs','vm')}else{$order=@('vm','cs')}
        foreach($name in $order){
            if($name -eq 'cs'){$p=$cs}else{$p=$vm}
            $p.StandardInput.WriteLine("go")
            if($i%19 -ge 10){
                $row=$p.StandardOutput.ReadLine()
                if(!$row){throw 'missing row'}
                $rows+=("$name"+[char]9+$row)
            }
            if($i -lt 75 -and $p.StandardOutput.ReadLine() -ne "ready"){throw "failure $name $i"}
        }
    }
    foreach($p in @($cs,$vm)){
        $p.WaitForExit()
        if($p.ExitCode -ne 0){throw 'worker error'}
    }
}finally{
    $cs.StandardInput.Close()
    $vm.StandardInput.Close()
}
$rows | Set-Content -Encoding ascii "$dir/paired.tsv"
$rows | ConvertFrom-Csv -Delimiter ([char]9) -Header tier,name,sample,ns | Group-Object tier,name | ForEach-Object { $a=@($_.Group | ForEach-Object {[double]$_.ns} | Sort-Object); "$($_.Name) $($a[4])" }
