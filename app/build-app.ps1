# Builds the OpenRustau program: OpenUtau's source with this folder's patch and
# the branding applied. Needs git and the .NET 10 SDK.
#
#   powershell -ExecutionPolicy Bypass -File app\build-app.ps1
#   powershell -ExecutionPolicy Bypass -File install.ps1 -OpenUtau app\out
param([string]$Dotnet = 'dotnet')
$ErrorActionPreference = 'Stop'
$version = '0.1.576'
$source = "$PSScriptRoot\source"
$out = "$PSScriptRoot\out"

function Invoke-Checked([scriptblock]$command) {
    & $command
    if ($LASTEXITCODE) { throw "Failed: $command" }
}

foreach ($folder in $source, $out) {
    if (Test-Path -LiteralPath $folder) { throw "$folder already exists. Delete it first." }
}
Invoke-Checked { git -c advice.detachedHead=false clone -q --depth 1 --branch $version https://github.com/openutau/OpenUtau.git $source }
Invoke-Checked { git -C $source apply --ignore-whitespace "$PSScriptRoot\openrustau.patch" }
$assets = "$source\OpenUtau\Assets"
Copy-Item "$PSScriptRoot\..\branding\OpenRustau.ico" "$assets\open-utau.ico"
Copy-Item "$PSScriptRoot\..\branding\OpenRustau.png" "$assets\OpenUtau.png"
Copy-Item "$PSScriptRoot\..\branding\logotype*.png" $assets
Invoke-Checked { & $Dotnet publish "$source\OpenUtau" -c Release -r win-x64 --self-contained true "-p:Version=$version" -o $out }
# The publish step leaves these two out; OpenUtau's own release adds them too.
$packages = if ($env:NUGET_PACKAGES) { $env:NUGET_PACKAGES } else { "$env:USERPROFILE\.nuget\packages" }
Copy-Item "$packages\microsoft.ai.directml\1.15.4\bin\x64-win\DirectML.dll" $out
'{"Channel":"stable"}' | Out-File "$out\prefs-default.json" -Encoding ascii
Move-Item "$out\OpenUtau.exe" "$out\OpenRustau.exe"
Write-Output "Built in $out"
