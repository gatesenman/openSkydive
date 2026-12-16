param(
    [string]$Installer = (Join-Path $PSScriptRoot '../target/release/bundle/nsis/openSkydive_0.1.2_x64-setup.exe'),
    [string]$Evidence = (Join-Path $HOME 'e2e-evidence')
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Drawing

$installerPath = (Resolve-Path -LiteralPath $Installer).Path
$installKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\openSkydive'
if (Test-Path -LiteralPath $installKey) { throw 'Uninstall your existing openSkydive NSIS installation before running the smoke test.' }
if (Get-Process openskydive-desktop -ErrorAction SilentlyContinue) { throw 'Close openSkydive before running the smoke test.' }

$id = [guid]::NewGuid().ToString('N')
$installPath = Join-Path $env:LOCALAPPDATA "openSkydive-smoke-$id"
$webviewPath = Join-Path $env:LOCALAPPDATA "openSkydive-smoke-webview-$id"
$uninstaller = Join-Path $installPath 'uninstall.exe'
$panel = $null
$savedWebview = $env:WEBVIEW2_USER_DATA_FOLDER

try {
    $install = Start-Process -FilePath $installerPath -ArgumentList "/S /D=$installPath" -Wait -PassThru
    if ($install.ExitCode -ne 0) { throw "NSIS setup failed: exit $($install.ExitCode)" }
    $exe = Join-Path $installPath 'openskydive-desktop.exe'
    foreach ($path in @($exe, (Join-Path $installPath 'openskydive-brain.exe'), $uninstaller)) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Installer did not provide $path" }
    }
    Write-Host 'NSIS: silent install succeeded; desktop, brain and uninstaller present'

    $env:WEBVIEW2_USER_DATA_FOLDER = $webviewPath
    $panel = Start-Process -FilePath $exe -PassThru
    $automation = [Windows.Automation.AutomationElement]
    $process = [Windows.Automation.PropertyCondition]::new($automation::ProcessIdProperty, $panel.Id)
    $title = [Windows.Automation.PropertyCondition]::new($automation::NameProperty, 'openSkydive')
    $windowCondition = [Windows.Automation.AndCondition]::new($process, $title)
    $onboarding = [Windows.Automation.PropertyCondition]::new($automation::AutomationIdProperty, 'settings-title')
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    do {
        if ($panel.HasExited) { throw "Installed desktop exited: $($panel.ExitCode)" }
        $window = $automation::RootElement.FindFirst([Windows.Automation.TreeScope]::Children, $windowCondition)
        $heading = if ($window) { $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $onboarding) }
        if ($heading) { break }
        Start-Sleep -Milliseconds 200
    } while ([DateTime]::UtcNow -lt $deadline)
    if (-not $heading) { throw 'First-run onboarding did not render in the installed desktop.' }

    New-Item -Path $Evidence -ItemType Directory -Force | Out-Null
    $rect = $window.Current.BoundingRectangle
    $image = [Drawing.Bitmap]::new([int]$rect.Width, [int]$rect.Height)
    $graphics = [Drawing.Graphics]::FromImage($image)
    try {
        $graphics.CopyFromScreen([int]$rect.X, [int]$rect.Y, 0, 0, $image.Size)
        $screenshot = Join-Path $Evidence 'brand-installer-smoke.png'
        $image.Save($screenshot, [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $image.Dispose()
    }
    Write-Host "NSIS: installed app rendered first-run onboarding; saved $screenshot"
} finally {
    if ($panel -and -not $panel.HasExited) { Stop-Process -Id $panel.Id; $panel.WaitForExit() }
    $env:WEBVIEW2_USER_DATA_FOLDER = $savedWebview
    if (Test-Path -LiteralPath $uninstaller) {
        $uninstall = Start-Process -FilePath $uninstaller -ArgumentList "/S _?=$installPath" -Wait -PassThru
        if ($uninstall.ExitCode -ne 0 -or
            (Test-Path -LiteralPath (Join-Path $installPath 'openskydive-desktop.exe')) -or
            (Test-Path -LiteralPath (Join-Path $installPath 'openskydive-brain.exe')) -or
            (Test-Path -LiteralPath $installKey)) { throw "Silent uninstall failed: exit $($uninstall.ExitCode)" }
        # NSIS leaves its own executable behind when run with _?=.
        Remove-Item -LiteralPath $uninstaller -Force -ErrorAction SilentlyContinue
        if (Test-Path -LiteralPath $installPath) { Remove-Item -LiteralPath $installPath }
        Write-Host 'NSIS: silent uninstall verified; binaries and uninstall registration removed'
    }
    if (Test-Path -LiteralPath $webviewPath) { Remove-Item -LiteralPath $webviewPath -Recurse -Force }
}
