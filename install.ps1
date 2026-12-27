# Creates a copy of OpenUtau that renders with OpenRustau.
# The OpenUtau it copies from is only read, never changed.
#
#   powershell -ExecutionPolicy Bypass -File install.ps1
param(
    [string]$OpenUtau = "$env:ProgramFiles\OpenUtau",
    [string]$Destination = "$env:LOCALAPPDATA\Programs\OpenRustau",
    [string]$Engine = '',
    [switch]$NoShortcut
)
$ErrorActionPreference = 'Stop'

if (-not $Engine) {
    $Engine = @("$PSScriptRoot\worldline.dll", "$PSScriptRoot\target\release\worldline.dll") |
        Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
}
if (-not $Engine -or -not (Test-Path -LiteralPath $Engine)) {
    throw 'worldline.dll not found. Run "cargo build --release" first.'
}
$exe = @('OpenRustau.exe', 'OpenUtau.exe') |
    Where-Object { Test-Path -LiteralPath "$OpenUtau\$_" } | Select-Object -First 1
if (-not $exe) {
    throw "OpenUtau not found in $OpenUtau. Pass its folder with -OpenUtau."
}
if (Test-Path -LiteralPath "$OpenUtau\worldline_original.dll") {
    throw "$OpenUtau already uses OpenRustau. Pass an unmodified OpenUtau."
}
if (Test-Path -LiteralPath $Destination) {
    throw "$Destination already exists. Delete it or pass another -Destination."
}

$from = [IO.Path]::GetFullPath($OpenUtau).TrimEnd('\') + '\'
$to = [IO.Path]::GetFullPath($Destination).TrimEnd('\') + '\'
if ($to.StartsWith($from, 'OrdinalIgnoreCase') -or $from.StartsWith($to, 'OrdinalIgnoreCase')) {
    throw 'The destination and the OpenUtau folder cannot contain each other.'
}

[IO.Directory]::CreateDirectory($Destination) | Out-Null
try {
    Get-ChildItem -LiteralPath $OpenUtau -Force | Copy-Item -Destination $Destination -Recurse
    # The original's uninstaller would remove the original.
    Remove-Item -LiteralPath "$Destination\uninst.exe" -ErrorAction SilentlyContinue
    Move-Item -LiteralPath "$Destination\worldline.dll" -Destination "$Destination\worldline_original.dll"
    Copy-Item -LiteralPath $Engine -Destination "$Destination\worldline.dll"
    # Tells the program to keep its data in Documents\OpenUtau, like OpenUtau does.
    if (-not (Test-Path -LiteralPath "$Destination\installed.txt")) {
        New-Item -ItemType File -Path "$Destination\installed.txt" | Out-Null
    }
} catch {
    # Created by this script a moment ago; a partial copy would not work.
    Remove-Item -LiteralPath $Destination -Recurse -Force -ErrorAction SilentlyContinue
    throw
}

if (-not $NoShortcut) {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut(
        (Join-Path ([Environment]::GetFolderPath('Programs')) 'OpenRustau.lnk'))
    $link.TargetPath = "$Destination\$exe"
    $link.WorkingDirectory = $Destination
    $link.Save()
}
Write-Output "Installed in $Destination"
