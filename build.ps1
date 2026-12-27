# Tests and builds the engine without leaving this computer's folder names in it.
#
#   powershell -ExecutionPolicy Bypass -File build.ps1
$ErrorActionPreference = 'Stop'
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$sep = [char]0x1f
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$PSScriptRoot=openrustau$sep--remap-path-prefix=$cargoHome=cargo"
foreach ($step in @('test', '--release', '--lib'), @('build', '--release')) {
    cargo @step --manifest-path "$PSScriptRoot\Cargo.toml"
    if ($LASTEXITCODE) { throw "cargo $($step[0]) failed" }
}
