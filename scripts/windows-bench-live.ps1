param([ValidateRange(1, 30)][int]$Samples = 5)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo run --locked --quiet -p openskydive -- bench live --samples $Samples
    if ($LASTEXITCODE) { throw 'Live benchmark failed' }
} finally {
    Pop-Location
}
