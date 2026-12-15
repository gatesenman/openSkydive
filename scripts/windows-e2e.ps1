param(
    [string]$Evidence = (Join-Path $HOME 'e2e-evidence'),
    [string]$Profile = 'release'
)

$ErrorActionPreference = 'Stop'
$binary = Join-Path (Split-Path -Parent $PSScriptRoot) "target\$Profile\openskydive-desktop.exe"
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) { throw "Build the desktop binary first: $binary" }
$root = Split-Path -Parent $PSScriptRoot
$file = Join-Path $Evidence "openskydive-$([guid]::NewGuid().ToString('N')).txt"
New-Item -ItemType Directory -Path $Evidence -Force | Out-Null
[IO.File]::WriteAllText($file, 'Disposable openSkydive test document')
Start-Process "$env:WINDIR\System32\notepad.exe" -ArgumentList ('"' + $file + '"')
$editor = $null
$app = $null
Push-Location $root
try {
    $prefix = [IO.Path]::GetFileNameWithoutExtension($file)
    for ($i = 0; $i -lt 40 -and -not $editor; $i++) {
        Start-Sleep -Milliseconds 250
        $editor = Get-Process notepad -ErrorAction SilentlyContinue |
            Where-Object { $_.MainWindowTitle.Contains($prefix) } | Select-Object -First 1
    }
    if (-not $editor) { throw "Disposable Notepad window did not open: $file" }
    $env:OPENSKYDIVE_E2E_TITLE = $editor.MainWindowTitle
    $cargo = Start-Process cargo.exe -NoNewWindow -Wait -PassThru -ArgumentList @(
        'test', '-p', 'skydive-platform', '--test', 'windows_e2e', '--', '--ignored', '--nocapture'
    )
    if ($cargo.ExitCode) { throw "Native Notepad E2E failed (exit $($cargo.ExitCode))" }
    $app = Start-Process $binary -PassThru
    for ($i = 0; $i -lt 40 -and -not $app.MainWindowHandle; $i++) {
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
}
