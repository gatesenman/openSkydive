param(
    [string]$Evidence = (Join-Path $HOME 'e2e-evidence'),
    [string]$Profile = 'release',
    [string]$CalculatorTitle = 'Calculator'
)

$ErrorActionPreference = 'Stop'
$binary = Join-Path (Split-Path -Parent $PSScriptRoot) "target\$Profile\openskydive-desktop.exe"
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) { throw "Build the desktop binary first: $binary" }
$brain = Join-Path (Split-Path -Parent $binary) 'openskydive-brain.exe'
if (-not (Test-Path -LiteralPath $brain -PathType Leaf)) { throw "Build the companion brain first: $brain" }
$root = Split-Path -Parent $PSScriptRoot
$file = Join-Path $Evidence "openskydive-$([guid]::NewGuid().ToString('N')).txt"
New-Item -ItemType Directory -Path $Evidence -Force | Out-Null
[IO.File]::WriteAllText($file, 'Disposable openSkydive test document')
$editor = $null
$app = $null
Push-Location $root
try {
    Start-Process "$env:WINDIR\System32\calc.exe"
    $calculator = $null
    for ($i = 0; $i -lt 40 -and -not $calculator; $i++) {
        Start-Sleep -Milliseconds 250
        $calculator = Get-Process | Where-Object { $_.MainWindowTitle -eq $CalculatorTitle } | Select-Object -First 1
    }
    if (-not $calculator) { throw "Calculator window not found: $CalculatorTitle" }
    $env:OPENSKYDIVE_E2E_CALCULATOR = $CalculatorTitle
    Start-Process "$env:WINDIR\System32\notepad.exe" -ArgumentList ('"' + $file + '"')
    $prefix = [IO.Path]::GetFileNameWithoutExtension($file)
    for ($i = 0; $i -lt 40 -and -not $editor; $i++) {
        Start-Sleep -Milliseconds 250
        $editor = Get-Process notepad -ErrorAction SilentlyContinue |
            Where-Object { $_.MainWindowTitle.Contains($prefix) } | Select-Object -First 1
    }
    if (-not $editor) { throw "Disposable Notepad window did not open: $file" }
    $env:OPENSKYDIVE_E2E_TITLE = $editor.MainWindowTitle
    $env:OPENSKYDIVE_E2E_EVIDENCE = $Evidence
    $cargo = Start-Process cargo.exe -NoNewWindow -Wait -PassThru -ArgumentList @(
        'test', '-p', 'skydive-platform', '--test', 'windows_e2e', '--', '--ignored', '--nocapture', '--test-threads=1'
    )
    if ($cargo.ExitCode) { throw "Native Windows E2E failed (exit $($cargo.ExitCode))" }
    $app = Start-Process $binary -PassThru
    for ($i = 0; $i -lt 40 -and $app.MainWindowTitle -ne 'openSkydive'; $i++) {
        Start-Sleep -Milliseconds 250
        $app.Refresh()
        if ($app.HasExited) { throw 'The built desktop app exited during startup' }
    }
    if (-not $app.MainWindowHandle) { throw 'The built desktop app did not open a window' }
    Write-Host "Desktop app launched: $($app.MainWindowTitle)"
    Write-Host "Leave both windows open for visual verification; target is $($editor.MainWindowTitle)"
} finally {
    Pop-Location
    Remove-Item Env:OPENSKYDIVE_E2E_TITLE -ErrorAction SilentlyContinue
    Remove-Item Env:OPENSKYDIVE_E2E_CALCULATOR -ErrorAction SilentlyContinue
    Remove-Item Env:OPENSKYDIVE_E2E_EVIDENCE -ErrorAction SilentlyContinue
}
