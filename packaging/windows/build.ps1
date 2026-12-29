# Run from any directory after cargo build --locked --release -p minerust-launcher.
[CmdletBinding()]
param(
    [string] $Binary,
    [string] $NsisArchive
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
if (!$Binary) { $Binary = Join-Path $root 'target/release/minerust-launcher.exe' }
$exe = Get-Item -LiteralPath $Binary
$version = $exe.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$' -or $exe.VersionInfo.ProductName -cne 'MineRust') {
    throw 'Expected a versioned MineRust Windows executable.'
}
$dir = New-Item -Path (Join-Path $root 'target/installer') -ItemType Directory -Force
$tools = New-Item -Path (Join-Path $root 'target/tools') -ItemType Directory -Force
$archiveHash = 'BA63DFFC4410EE89193E1CB5A41989991BD77C61068DA17E3156D136B7B0B3D8'
if (!$NsisArchive) {
    $NsisArchive = Join-Path $tools 'nsis-3.13.zip'
    if (!(Test-Path -LiteralPath $NsisArchive) -or (Get-FileHash -LiteralPath $NsisArchive).Hash -ne $archiveHash) {
        $url = 'https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip'
        Invoke-WebRequest -Uri $url -OutFile $NsisArchive -TimeoutSec 90
    }
}
if ((Get-FileHash -LiteralPath $NsisArchive).Hash -ne $archiveHash) { throw 'Incorrect NSIS 3.13 SHA-256' }
Expand-Archive -LiteralPath $NsisArchive -DestinationPath $tools.FullName -Force
$compiler = Join-Path $tools.FullName 'nsis-3.13/Bin/makensis.exe'
$output = Join-Path $dir.FullName 'MineRust-windows-x86_64.exe'
$digest = (Get-FileHash -LiteralPath $exe.FullName).Hash
$size = [Math]::Ceiling($exe.Length / 1KB)
& $compiler /V2 /WX /INPUTCHARSET UTF8 "/DVERSION=$version" "/DBINARY=$($exe.FullName)" "/DOUTPUT=$output" "/DDIGEST=$digest" "/DSIZE_KB=$size" (Join-Path $PSScriptRoot 'MineRust.nsi')
if ($LASTEXITCODE) { throw 'NSIS compilation failed' }
$probe = Start-Process -FilePath $output -ArgumentList '--check-build', $version -WindowStyle Hidden -PassThru -Wait
if ($probe.ExitCode -ne 0) { throw 'Installer version probe failed' }
Write-Output "MineRust $version Windows installer"
Get-FileHash -LiteralPath $output | Format-List
