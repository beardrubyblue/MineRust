# Run the final package only on a fresh, disposable GitHub-hosted Windows VM.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$IsWindows) {
    throw 'This installation test requires a disposable GitHub-hosted Windows runner.'
}
$setup = $env:MINERUST_TEST_INSTALLER
$version = $env:LAUNCHER_VERSION
$expected = (Get-FileHash -LiteralPath $env:MINERUST_TEST_BUILD).Hash
$app = Join-Path $env:LOCALAPPDATA 'Programs\MineRust'
$binary = Join-Path $app 'MineRust.exe'
$uninstall = Join-Path $app 'Uninstall.exe'
$profileDir = Join-Path $env:LOCALAPPDATA 'MineRust'
$registration = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MineRust'
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) 'MineRust.lnk'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'MineRust.lnk'
foreach ($item in $app,$profileDir,$registration,$desktop,$menu) {
    if (Test-Path -LiteralPath $item) { throw 'Expected a clean Windows profile' }
}

function Invoke-MineRustSetup([int]$ExpectedCode = 0) {
    $process = Start-Process -FilePath $setup -ArgumentList '/S' -WindowStyle Hidden -PassThru -Wait
    if ($process.ExitCode -ne $ExpectedCode) { throw "Setup exited with $($process.ExitCode), expected $ExpectedCode" }
}

function Assert-MineRustInstallation {
    $entry = Get-ItemProperty -LiteralPath $registration
    if ($entry.DisplayVersion -ne $version -or $entry.InstallLocation -ne $app) { throw 'Wrong Windows registration' }
    if ((Get-FileHash -LiteralPath $binary).Hash -ne $expected) { throw 'Wrong installed program' }
    $shell = New-Object -ComObject WScript.Shell
    if ($shell.CreateShortcut($menu).TargetPath -ne $binary) { throw 'Broken Start menu shortcut' }
    if (!(Test-Path -LiteralPath $uninstall -PathType Leaf)) { throw 'Missing uninstaller' }
    Assert-MineRustData
}

function Assert-MineRustData {
    if ((Get-Content -LiteralPath $world -Raw) -ne 'world' -or (Get-Content -LiteralPath $prefs -Raw) -ne 'settings') {
        throw 'Setup modified existing player data'
    }
}

# The first public version was portable: data exists, registration does not.
$world = Join-Path $profileDir 'versions\1.21.1\game\saves\Test\level.dat'
$prefs = Join-Path $profileDir 'settings.toml'
New-Item -ItemType Directory -Path (Split-Path -Parent $world) -Force | Out-Null
Set-Content -LiteralPath $world -Value 'world' -NoNewline
Set-Content -LiteralPath $prefs -Value 'settings' -NoNewline
Invoke-MineRustSetup
Assert-MineRustInstallation
if ((New-Object -ComObject WScript.Shell).CreateShortcut($desktop).TargetPath -ne $binary) { throw 'Broken desktop shortcut' }
Write-Output 'First setup with existing portable data passed'

# Simulate an older registered installation, then a same-version repair.
Remove-Item -LiteralPath $desktop
Set-ItemProperty -LiteralPath $registration -Name DisplayVersion -Value '0.1.0'
Set-Content -LiteralPath $binary -Value 'previous executable fixture'
Invoke-MineRustSetup
Assert-MineRustInstallation
if (Test-Path -LiteralPath $desktop) { throw 'Recreated an unwanted desktop shortcut' }
Set-Content -LiteralPath $binary -Value 'damaged executable fixture'
Invoke-MineRustSetup
Assert-MineRustInstallation
Write-Output 'Upgrade and same-version repair passed'

$owner = [Threading.Mutex]::new($true,'Local\MineRust.Launcher.1')
try { Invoke-MineRustSetup 3 } finally { $owner.ReleaseMutex(); $owner.Dispose() }
Assert-MineRustInstallation
$watcher = [Threading.Mutex]::new($false,'Local\MineRust.Playing.1')
try { Invoke-MineRustSetup 3 } finally { $watcher.Dispose() }
Assert-MineRustInstallation
Set-ItemProperty -LiteralPath $registration -Name DisplayVersion -Value '9999.0.0'
Invoke-MineRustSetup 5
if ((Get-ItemProperty -LiteralPath $registration).DisplayVersion -ne '9999.0.0') { throw 'Downgrade was allowed' }
Set-ItemProperty -LiteralPath $registration -Name DisplayVersion -Value $version
Assert-MineRustInstallation
Write-Output 'Busy and downgrade protection passed'

$process = Start-Process -FilePath $uninstall -ArgumentList '/S' -WindowStyle Hidden -PassThru -Wait
if ($process.ExitCode -ne 0) { throw 'Uninstall failed' }
foreach ($item in $binary,$registration,$desktop,$menu) {
    if (Test-Path -LiteralPath $item) { throw 'Windows uninstall left registered program files' }
}
Assert-MineRustData
Write-Output 'Uninstall preserved user settings and worlds'
