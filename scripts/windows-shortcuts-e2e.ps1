param([string]$Evidence = (Join-Path $HOME 'e2e-evidence'), [switch]$Early, [switch]$Responses, [switch]$Qwen, [switch]$ComputerUse, [switch]$Inspection, [switch]$Onboarding, [switch]$Presets, [switch]$LocalModel, [switch]$FinalScreenshots, [ValidateSet('en', 'zh-CN', 'ja', 'ko')][string]$Language, [string]$DesktopExe, [string]$OfflineWav)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = if ($DesktopExe) { (Resolve-Path -LiteralPath $DesktopExe).Path } else { Join-Path $root 'target/debug/openskydive-desktop.exe' }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
if ($FinalScreenshots -or $Language -or $Presets -or $LocalModel) { Add-Type -AssemblyName System.Drawing }
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class ShortcutWindow {
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string className, string title);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint message, UIntPtr size, StringBuilder text, uint flags, uint ms, out UIntPtr result);
    public static string ReadEditor(IntPtr editor) {
        var text = new StringBuilder(1024);
        UIntPtr length;
        if (SendMessageTimeout(editor, 0x000D, (UIntPtr)text.Capacity, text, 2, 1000, out length) == IntPtr.Zero)
            throw new InvalidOperationException("Could not read scratch editor text");
        return text.ToString().Trim();
    }
}
'@

function Wait-For($Label, [scriptblock]$Check, [int]$Seconds = 12) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        $result = & $Check
        if ($result) { return $result }
        Start-Sleep -Milliseconds 120
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Timed out: $Label"
}

function Named($Scope, $Name, $Type) {
    $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, $Name)
    if ($Type) {
        $typeCondition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $Type)
        $condition = [Windows.Automation.AndCondition]::new($condition, $typeCondition)
    }
    $Scope.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
}

function Save-FinalScreen($Name) {
    if (-not ($FinalScreenshots -or $Language -or $Presets -or $LocalModel)) { return }
    Start-Sleep -Milliseconds 300
    $rect = $window.Current.BoundingRectangle
    $size = [Drawing.Size]::new([int]$rect.Width, [int]$rect.Height)
    $image = [Drawing.Bitmap]::new($size.Width, $size.Height)
    $graphics = [Drawing.Graphics]::FromImage($image)
    try {
        $graphics.CopyFromScreen([int]$rect.X, [int]$rect.Y, 0, 0, $size)
        $file = if ($OfflineWav) { "offline-voice-$Language-$Name.png" } elseif ($Presets -or $LocalModel) { "$Name.png" } elseif ($Language) { "i18n-$Language-$Name.png" } else { "final-$Name.png" }
        $image.Save((Join-Path $Evidence $file), [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $image.Dispose()
    }
}

function Press($Name) {
    $node = Wait-For "enabled button $Name" {
        $button = Named $window $Name ([Windows.Automation.ControlType]::Button)
        if ($button -and $button.Current.IsEnabled) { $button }
    }
    $pattern = $null
    if ($node.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
        $pattern.Invoke()
    } else {
        if (-not ('ShortcutInput' -as [type])) { & "$PSScriptRoot/windows-sendinput.ps1" }
        $point = $node.GetClickablePoint()
        [ShortcutInput]::Click($point.X, $point.Y)
    }
}

function Mode($Name) {
    Press $Name
    $null = Wait-For "$Name mode selected" {
        $node = Named $window $Name ([Windows.Automation.ControlType]::Button)
        $pattern = $null
        if ($node -and $node.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
            $pattern.Current.ToggleState -eq [Windows.Automation.ToggleState]::On
        }
    }
}

function Fill($Name, $Value) {
    $node = Wait-For "field $Name" { Named $window $Name ([Windows.Automation.ControlType]::Edit) }
    $node.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($Value)
}

function Pick($Name, $Option, [switch]$Refresh) {
    $null = Wait-For "select '$Option' in '$Name'" {
        $select = Named $window $Name ([Windows.Automation.ControlType]::ComboBox)
        if (-not $select) { return }
        try {
            $expand = $select.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern)
            if ($expand.Current.ExpandCollapseState -eq [Windows.Automation.ExpandCollapseState]::Collapsed) {
                $expand.Expand()
            }
            $item = Named $window $Option ([Windows.Automation.ControlType]::ListItem)
            if (-not $item) { $item = Named $select $Option }
            if ($item) {
                $item.GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()
                return $true
            }
            if ($Refresh) {
                if ($expand.Current.ExpandCollapseState -eq [Windows.Automation.ExpandCollapseState]::Expanded) {
                    $expand.Collapse()
                }
                Press 'Refresh windows'
            }
        } catch [Windows.Automation.ElementNotAvailableException] {
            # React can replace the option list during a window refresh.
        }
    }
}

New-Item -ItemType Directory -Path $Evidence -Force | Out-Null
$wav = Join-Path $Evidence 'shortcut-voice.wav'
$document = Join-Path $Evidence "openskydive-shortcuts-$PID.txt"
$log = Join-Path $Evidence 'v6-shortcut-mock.log'
$errLog = Join-Path $Evidence 'v6-shortcut-mock-errors.log'
$panelLog = Join-Path $Evidence 'shortcut-panel-errors.log'
if ($Early -and $FinalScreenshots) {
    $env:OPENSKYDIVE_TEST_POLICY_FILE = Join-Path $Evidence "shortcut-policy-$PID.json"
}
if ($OfflineWav -and -not $Language) { throw '-OfflineWav requires -Language' }
$env:OPENSKYDIVE_TEST_WAV = if ($OfflineWav) { (Resolve-Path -LiteralPath $OfflineWav).Path } else { $wav }
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Evidence "shortcut-webview-$([guid]::NewGuid())"
'Disposable shortcut test document' | Set-Content -LiteralPath $document
$mock = $editor = $panel = $talk = $null
try {
    $mockArgs = @('-u', ('"' + (Join-Path $PSScriptRoot 'windows-v5-mock.py') + '"'), ('"' + $wav + '"'), '--port', '8777')
    if ($Early) { $mockArgs += '--early' }
    if ($LocalModel) { $mockArgs += '--local-model' }
    if ($Language) { $mockArgs += @('--locale', $Language) }
    if ($OfflineWav) { $mockArgs += '--offline-voice' }
    if ($Qwen) {
        $mock = Start-Process powershell.exe -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File',
            ('"' + (Join-Path $PSScriptRoot 'windows-qwen-mock.ps1') + '"')) -RedirectStandardOutput $log -RedirectStandardError $errLog -PassThru
        $null = Wait-For 'Qwen fixture ready' { Select-String -LiteralPath $log -Pattern 'Qwen mock ready' -Quiet }
    } else {
        $mock = Start-Process python.exe -ArgumentList $mockArgs -RedirectStandardOutput $log -RedirectStandardError $errLog -PassThru
        $null = Wait-For 'STT fixture ready' { Select-String -LiteralPath $log -Pattern 'Mock ready' -Quiet }
    }
    Start-Process notepad.exe -ArgumentList ('"' + $document + '"')
    $editor = Wait-For 'scratch Notepad window' {
        Get-Process notepad -ErrorAction SilentlyContinue |
            Where-Object { $_.MainWindowTitle -like "*openskydive-shortcuts-$PID*" } | Select-Object -First 1
    }
    $panel = Start-Process $exe -WindowStyle Hidden -RedirectStandardError $panelLog -PassThru
    $automation = [Windows.Automation.AutomationElement]
    $pidCondition = [Windows.Automation.PropertyCondition]::new($automation::ProcessIdProperty, $panel.Id)
    $window = Wait-For 'native panel HWND' {
        $nameCondition = [Windows.Automation.PropertyCondition]::new($automation::NameProperty, 'openSkydive')
        $automation::RootElement.FindFirst([Windows.Automation.TreeScope]::Children, [Windows.Automation.AndCondition]::new($pidCondition, $nameCondition))
    } 30
    $hwnd = [IntPtr]$window.Current.NativeWindowHandle
    $null = Wait-For 'panel visibly initialized' { [ShortcutWindow]::IsWindowVisible($hwnd) }
    $null = Wait-For 'panel setup or workspace' { (Named $window 'Set up later') -or (Named $window 'Settings') }
    if ($OfflineWav -and $Language -eq 'en') {
        Press 'Continue'
        Press 'Use a free local model (no key)'
        Press 'Continue'
        Press 'Continue'
        Press 'Continue'
        $null = Wait-For 'offline voice onboarding' { Named $window 'Offline voice' }
        if (-not (Named $window 'Offline voice is ready.')) {
            Press 'Download offline voice'
            $null = Wait-For 'verified official Whisper model download' { Named $window 'Offline voice is ready.' } 180
        }
        Save-FinalScreen 'onboarding'
        Press 'Finish setup'
    }
    if ($LocalModel) {
        Press 'Continue'
        Press 'Use a free local model (no key)'
        Press 'Advanced connection settings'
        Fill 'Base URL (optional)' 'http://127.0.0.1:8777'
        Press 'Advanced connection settings'
        $null = Wait-For 'loopback Ollama detected' { Named $window 'Ollama is running on this computer.' }
        if (Named $window 'API key') { throw 'Local setup requested a key' }
        Fill 'Model name' 'manual-before-download'
        Save-FinalScreen 'local-model-onboarding'
        Press 'Download model'
        $null = Wait-For 'local disk space error' { Named $window 'Not enough available storage. Free up disk space and retry.' }
        Save-FinalScreen 'local-model-error'
        Press 'Retry download'
        $null = Wait-For 'download progress' { Named $window 'Download progress' }
        $null = Wait-For 'download byte progress' { Named $window '45% of current file' }
        Save-FinalScreen 'local-model-download'
        $null = Wait-For 'download installed and selected' {
            $field = Named $window 'Model name' ([Windows.Automation.ControlType]::Edit)
            $field -and $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value -match '^qwen2\.5vl:[37]b$' -and
                (Named $window 'Local model ready.')
        }
        Write-Host 'Local model: keyless onboarding, mock Ollama detection, disk error recovery, download progress, and automatic model selection verified'
        return
    }
    if ($Onboarding) {
        $null = Wait-For 'first-run setup' { Named $window 'Set up openSkydive' }
        Pick 'Setup target' $editor.MainWindowTitle -Refresh
        Press 'Check readiness'
        $null = Wait-For 'selected-window setup readiness' {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -like 'Desktop access ready:*' } | Select-Object -First 1
        }
        Save-FinalScreen 'onboarding'
        Press 'Continue'
        $null = Wait-For 'provider step' { Named $window 'Provider' ([Windows.Automation.ControlType]::ComboBox) }
        Press 'Continue'
        $null = Wait-For 'disclosure step' { Named $window 'What leaves this device' }
        Press 'Continue'
        Press 'Run local test'
        $null = Wait-For 'local setup test completed' {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -like 'Local test complete:*' } | Select-Object -First 1
        }
        Press 'Finish setup'
        $null = Wait-For 'onboarding finished' { -not (Named $window 'Set up later') -and (Named $window 'Settings') }
        Write-Host 'Onboarding: selected-window readiness, provider, disclosure, and local test completed'
        Save-FinalScreen 'floating'
        Press 'Switch to mini mode'
        $null = Wait-For 'mini panel' { Named $window 'Expand from mini mode' }
        Save-FinalScreen 'mini'
        Press 'Expand from mini mode'
        Press 'Settings'
        $null = Wait-For 'settings visible' { Named $window 'Close settings' }
        Save-FinalScreen 'settings'
        if ($FinalScreenshots) {
            Mode 'Light'
            Press 'Done'
            $null = Wait-For 'light workspace visible' { -not (Named $window 'Close settings') -and (Named $window 'Control your computer by voice') }
            Save-FinalScreen 'light'
        }
        return
    }
    if (Named $window 'Set up later') { Press 'Set up later' }
    if ($Early) {
        & "$PSScriptRoot/windows-sendinput.ps1"
    } else {
        & "$PSScriptRoot/windows-sendinput.ps1" Summon
        $null = Wait-For 'SendInput hides window' { -not [ShortcutWindow]::IsWindowVisible($hwnd) }
        & "$PSScriptRoot/windows-sendinput.ps1" Summon
        $null = Wait-For 'SendInput restores window' { [ShortcutWindow]::IsWindowVisible($hwnd) }
        Write-Host 'SendInput Ctrl+Shift+Space: native panel hidden and restored'
    }

    if ($Inspection) {
        Pick 'Target window' $editor.MainWindowTitle -Refresh
        Press 'Inspect target'
        $null = Wait-For 'local inspection populated' {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -match '^[1-9][0-9]* accessible elements' } | Select-Object -First 1
        }
        if (Named $window 'Disposable shortcut test document') { throw 'Inspection exposed the editor value' }
        Save-FinalScreen 'inspector'
        $control = Wait-For 'inspector editor row' {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -match '^Text Editor.+(edit|document)$' } | Select-Object -First 1
        }
        Press $control.Current.Name
        Press 'Circle control'
        $overlay = Wait-For 'circle annotation rendered' {
            $automation::RootElement.FindAll([Windows.Automation.TreeScope]::Children, $pidCondition) |
                Where-Object { $_.Current.NativeWindowHandle -ne $hwnd.ToInt32() -and (Named $_ 'Circle annotation') } |
                Select-Object -First 1
        }
        Press 'Point to control'
        $null = Wait-For 'arrow annotation rendered' { Named $overlay 'Arrow annotation' }
        Press 'Clear annotation'
        $null = Wait-For 'annotation cleared' { -not (Named $overlay 'Arrow annotation') }
        Press 'Refresh inspection'
        Press 'Close inspection'
        $null = Wait-For 'inspection closed' { -not (Named $window 'Inspect selected window') }
        Write-Host 'Inspection: accessible elements shown without the scratch editor value; overlay circle and arrow rendered and cleared'
        return
    }
    if ($Presets) { Press 'Set up voice' } else { Press 'Settings' }
    if ($Presets) {
        $null = Wait-For 'local brain connected' { Named $window 'Connected' }
        $recommended = Wait-For 'recommended OpenRouter model' { Named $window 'Model name' ([Windows.Automation.ControlType]::Edit) }
        if ($recommended.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value -ne 'google/gemini-3.1-flash-lite') {
            throw 'OpenRouter did not default to the recommended model'
        }
        if (Named $window 'Base URL') { throw 'OpenRouter unexpectedly exposes a URL' }
        Pick 'Provider' 'Custom (OpenAI-compatible)'
        Fill 'Base URL' 'http://127.0.0.1:8777/presets/v1'
        $null = Wait-For 'fixture key editor' {
            if (Named $window 'Replace' ([Windows.Automation.ControlType]::Button)) { Press 'Replace' }
            Named $window 'API key' ([Windows.Automation.ControlType]::Edit)
        }
        Fill 'API key' 'presets-fixture'
        Press 'Save key'
        $null = Wait-For 'key stored in OS keychain' { Named $window 'Saved in the OS keychain' }
        Fill 'Search available models' 'search'
        Pick 'Available models' 'fixture-search'
        Press 'Test connection'
        $null = Wait-For 'connection verified' { Named $window 'Connection successful. The model is listed by the provider.' }
        Fill 'Model name' 'missing'
        Press 'Test connection'
        $null = Wait-For 'model missing' { Named $window ("The selected model is not in the provider" + [char]0x2019 + "s model list.") }
        Press 'Replace'
        Fill 'API key' 'presets-invalid'
        Press 'Save key'
        $null = Wait-For 'invalid key rejected' { Named $window 'The provider rejected this API key or its permissions.' }
        Press 'Remove key'
        $null = Wait-For 'fixture key removed' { Named $window 'Key removed from the OS keychain.' }
        Pick 'Provider' 'Local (Ollama)'
        if (Named $window 'API key') { throw 'Ollama unexpectedly asks for a key' }
        Press 'Advanced connection settings'
        Fill 'Base URL (optional)' 'http://127.0.0.1:8777'
        Press 'Refresh models'
        $null = Wait-For 'Ollama list loaded' { Named $window 'Available models' }
        Press 'Advanced connection settings'
        Press 'Test connection'
        $null = Wait-For 'Ollama catalog verified' { Named $window 'Connection successful. The model is listed by the provider.' }
        Save-FinalScreen 'settings-presets'
        Write-Host 'Presets: OpenRouter default and local brain; key save and replacement; searchable models, successful connection, missing model, invalid key, and keyless Ollama verified'
        return
    }
    if ($OfflineWav) { Pick 'Provider' 'Local (Ollama)' }
    elseif ($Qwen) { Pick 'Provider' 'Qwen Omni (experimental)' }
    elseif ($ComputerUse) { Pick 'Provider' 'Gemini Computer Use' }
    elseif ($Responses) { Pick 'Provider' 'OpenAI Responses' }
    else { Pick 'Provider' 'Custom (OpenAI-compatible)' }
    Fill 'Model name' 'fixture'
    if ($Qwen) {
        Press 'Advanced connection settings'
        Fill 'WebSocket URL (optional)' 'ws://127.0.0.1:8776/'
    } elseif ($ComputerUse -or $Responses -or $OfflineWav) {
        Press 'Advanced connection settings'
        Fill 'Base URL (optional)' 'http://127.0.0.1:8777/v1'
    } else {
        Fill 'Base URL' 'http://127.0.0.1:8777/v1'
    }
    if ($Qwen -or $ComputerUse -or ($Early -and $FinalScreenshots)) {
        $share = Wait-For 'Share screenshots checkbox' {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.ControlType -eq [Windows.Automation.ControlType]::CheckBox -and
                    $_.Current.Name -like 'Share screenshots with the provider*' } | Select-Object -First 1
        }
        $share.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle()
    }
    Press 'Done'
    Pick 'Target window' $editor.MainWindowTitle -Refresh
    $null = Wait-For 'scratch Notepad selected' {
        (Named $window $editor.MainWindowTitle.ToUpperInvariant() ([Windows.Automation.ControlType]::Text)) -or
            (Named $window $editor.MainWindowTitle ([Windows.Automation.ControlType]::Text))
    }
    Mode 'Drive'
    $editorControl = Wait-For 'Notepad editor control' {
        $editor.Refresh()
        if (-not $editor.MainWindowHandle) { return }
        foreach ($class in 'Edit', 'RichEditD2DPT') {
            $child = [ShortcutWindow]::FindWindowEx($editor.MainWindowHandle, [IntPtr]::Zero, $class, $null)
            if ($child -ne [IntPtr]::Zero) { return $child }
        }
    }
    if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'Disposable shortcut test document') { throw 'Wrong scratch document selected' }
    if ($Language) {
        $fixtures = Get-Content -Raw -Encoding UTF8 (Join-Path $PSScriptRoot 'i18n-fixtures.json') | ConvertFrom-Json
        $fixture = $fixtures.$Language
        Press 'Settings'
        Pick 'Language' $fixture.choice
        $null = Wait-For 'localized settings' { Named $window $fixture.settings }
        Press $fixture.done
        if ($OfflineWav) {
            Mode $fixture.drive
            & "$PSScriptRoot/windows-sendinput.ps1" Talk -TalkMilliseconds 7000
            $null = Wait-For 'real Whisper transcript reached Notepad' {
                [ShortcutWindow]::ReadEditor($editorControl) -eq $fixture.spoken_value
            } 60
            $null = Wait-For 'offline voice planner completion' { Named $window $fixture.complete } 30
            Save-FinalScreen 'floating'
            Write-Host "Offline voice ${Language}: real Whisper Base, matched transcript, and Notepad write verified"
            return
        }
        $textToggle = @{ 'en' = 'Type instead'; 'zh-CN' = (-join [char[]](0x6539,0x7528,0x6587,0x5B57)); 'ja' = (-join [char[]](0x30C6,0x30AD,0x30B9,0x30C8,0x3067,0x5165,0x529B)); 'ko' = (-join [char[]](0xD14D,0xC2A4,0xD2B8,0xB85C,0x20,0xC785,0xB825)) }
        Press $textToggle[$Language]
        $null = Wait-For 'localized workspace' { Named $window $fixture.message }
        Save-FinalScreen 'floating'
        Mode $fixture.background
        Fill $fixture.message $fixture.typed
        Press $fixture.send
        $null = Wait-For 'localized approval' { (Named $window $fixture.pending) -and (Named $window $fixture.approve) }
        Save-FinalScreen 'approval'
        if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'Disposable shortcut test document') { throw 'Text applied before approval' }
        Press $fixture.approve
        $null = Wait-For 'localized typed request applied' { [ShortcutWindow]::ReadEditor($editorControl) -eq $fixture.typed_value }
        $null = Wait-For 'localized completion' { Named $window $fixture.complete }
        Mode $fixture.drive
        & "$PSScriptRoot/windows-sendinput.ps1" Talk
        $null = Wait-For 'localized PTT request applied' { [ShortcutWindow]::ReadEditor($editorControl) -eq $fixture.spoken_value }
        Write-Host "i18n ${Language}: localized settings and approval; typed and mock-STT PTT writes verified in Notepad"
        return
    }
    Press 'Type instead'
    if ($ComputerUse) {
        Fill 'Message' 'type Computer Use verified'
        Press 'Send message'
        $null = Wait-For 'Computer Use waits for confirmation' { Named $window 'Approve' ([Windows.Automation.ControlType]::Button) }
        if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'Disposable shortcut test document') { throw 'Computer Use wrote before approval' }
        Press 'Approve'
        $null = Wait-For 'Computer Use action updated scratch document' {
            [ShortcutWindow]::ReadEditor($editorControl) -eq 'Computer Use verified'
        }
        $null = Wait-For 'Computer Use mock received verified receipt' {
            Select-String -LiteralPath $errLog -Pattern 'Mock Computer Use: finish' -Quiet
        }
        Write-Host 'Gemini Computer Use: screenshot grounding reached local approval; Notepad write verified after approval'
        return
    }
    if ($Qwen) {
        Fill 'Message' 'type Qwen verified'
        Press 'Send message'
        try {
            $null = Wait-For 'Qwen action updated scratch document' {
                [ShortcutWindow]::ReadEditor($editorControl) -eq 'Qwen verified'
            }
        } catch {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                ForEach-Object { $_.Current.Name } | Where-Object { $_ } | ForEach-Object { Write-Host "Panel: $_" }
            Get-Content -LiteralPath $panelLog | ForEach-Object { Write-Host "Native: $_" }
            Get-Content -LiteralPath $errLog | ForEach-Object { Write-Host "Mock: $_" }
            throw
        }
        $null = Wait-For 'Qwen mock received the JPEG and gate receipt' {
            (Select-String -LiteralPath $log -Pattern 'Qwen JPEG received' -Quiet) -and
                (Select-String -LiteralPath $log -Pattern 'Qwen accessibility lookup verified' -Quiet) -and
                (Select-String -LiteralPath $log -Pattern 'Qwen gate receipt verified' -Quiet)
        }
        Write-Host 'Qwen Omni: desktop streamed a JPEG, resolved a Live accessibility lookup, and verified a gated mock action in Notepad'
        return
    }
    if ($Responses) {
        Press 'Settings'
        Press 'Check readiness'
        $null = Wait-For 'local accessibility and microphone checks in Settings' {
            $names = $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                ForEach-Object { $_.Current.Name }
            ($names -match 'Desktop access ready: [1-9][0-9]* accessible elements found') -and
                ($names -match 'Default microphone found|No usable default microphone found')
        }
        $null = Wait-For 'provider data disclosure in Settings' { Named $window 'What leaves this device' }
        Write-Host 'Setup: verified selected-window accessibility, microphone status and data disclosure in desktop Settings'
        Press 'Done'
        $null = Wait-For 'Setup dialog closed' { -not (Named $window 'Check readiness') }
        Fill 'Message' 'type Responses verified'
        Press 'Send message'
        try {
            $null = Wait-For 'Responses action updated scratch document' {
                [ShortcutWindow]::ReadEditor($editorControl) -eq 'Responses verified'
            }
        } catch {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                ForEach-Object { $_.Current.Name } | Where-Object { $_ } | ForEach-Object { Write-Host "Panel: $_" }
            Get-Content -LiteralPath $errLog | ForEach-Object { Write-Host "Mock: $_" }
            throw
        }
        $null = Wait-For 'Responses mock received the provider request' {
            Select-String -LiteralPath $errLog -Pattern 'Mock Responses planner: type_text' -Quiet
        }
        Write-Host 'OpenAI Responses: selected in desktop Settings; mock action verified in Notepad'
        return
    }
    if ($Early) {
        $inputScript = Join-Path $PSScriptRoot 'windows-sendinput.ps1'
        $talk = Start-Process powershell.exe -WindowStyle Hidden -ArgumentList @(
            '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $inputScript + '"'),
            '-Shortcut', 'Talk', '-TalkMilliseconds', '10000'
        ) -PassThru
    } else {
        & "$PSScriptRoot/windows-sendinput.ps1" Talk
    }
    try {
        $null = Wait-For 'voice action updated scratch document' { [ShortcutWindow]::ReadEditor($editorControl) -eq 'WAV verified' }
    } catch {
        Write-Host "Scratch document: $([ShortcutWindow]::ReadEditor($editorControl))"
        $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
            ForEach-Object { $_.Current.Name } | Where-Object { $_ } | ForEach-Object { Write-Host "Panel: $_" }
        Get-Content -LiteralPath $panelLog | ForEach-Object { Write-Host "Native: $_" }
        throw
    }
    if ($Early) {
        if ($talk.HasExited) { throw 'The action was not observed before the hold-to-talk process released the keys' }
        if (-not (Select-String -LiteralPath $errLog -Pattern 'Mock early decision: complete' -Quiet)) { throw 'No early decision request' }
        if (@(Select-String -LiteralPath $errLog -Pattern 'Mock STT:').Count -ne 2) { throw 'Expected two partial transcriptions and no final transcription before the write' }
        Write-Host 'Early PTT: Notepad write verified while SendInput Ctrl+Space is still held'
        if ($FinalScreenshots) {
            $null = Wait-For 'voice transcript visible' { Named $window 'Voice transcript' }
            Save-FinalScreen 'voice'
        }
        $talk.WaitForExit()
        if ($talk.ExitCode) { throw "Hold-to-talk input failed (exit $($talk.ExitCode))" }
    }
    $null = Wait-For 'voice task ended' {
        $mode = Named $window 'Background' ([Windows.Automation.ControlType]::Button)
        $mode -and $mode.Current.IsEnabled
    }
    if (-not (Select-String -LiteralPath $errLog -Pattern 'Mock STT:' -Quiet)) { throw 'No STT request' }
    Write-Host 'SendInput Ctrl+Space: held and released; WAV reached STT and Notepad action verified'
    if ($Early -and $FinalScreenshots) {
        Press 'Latency'
        $null = Wait-For 'three latency samples' {
            $samples = @($window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -match '^[0-9]+ ms$' })
            $samples.Count -ge 3
        }
        Save-FinalScreen 'latency'
        Press 'Latency'
        Write-Host 'Latency: speech-to-action, action-to-frame, and frame-to-planner timings displayed'
        Press 'Action history'
        $null = Wait-For 'verified history receipt' {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -match '^type text.+verified$' } | Select-Object -First 1
        }
        Save-FinalScreen 'history'
        Press 'Re-highlight target'
        $null = Wait-For 'history replay accepted' { -not (Named $window 'Close history') }
        if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'WAV verified') { throw 'History replay changed the scratch document' }
        Write-Host 'History: verified receipt shown; visual replay leaves the scratch document unchanged'
        Press 'Settings'
        Press 'Safety policy'
        Pick 'Safety rule' 'Deny'
        Press 'Save safety rule'
        $null = Wait-For 'deny policy saved' { Named $window 'Safety rule saved.' }
        Save-FinalScreen 'policy'
        Press 'Done'
        Fill 'Message' 'type stopped fixture'
        Press 'Send message'
        $null = Wait-For 'native policy denied action' { Named $window 'This action is denied by your safety policy.' }
        if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'WAV verified') { throw 'Denied action changed the scratch document' }
        Press 'Settings'
        Press 'Safety policy'
        Pick 'Safety rule' 'Always ask'
        Press 'Save safety rule'
        $null = Wait-For 'always ask policy saved' { Named $window 'Safety rule saved.' }
        Press 'Done'
        Fill 'Message' 'type stopped fixture'
        Press 'Send message'
        $null = Wait-For 'policy promotes automatic action to approval' { Named $window 'Approve' }
        Press 'Reject'
        if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'WAV verified') { throw 'Always-ask action ran without approval' }
        Press 'Settings'
        Press 'Safety policy'
        Pick 'Safety rule' 'Auto when locally safe'
        Press 'Save safety rule'
        $null = Wait-For 'auto policy saved' { Named $window 'Safety rule saved.' }
        Press 'Done'
        Write-Host 'Policy: deny blocks Drive, always ask requires approval, and auto saves without weakening Background approval'
    }

    Mode 'Background'
    foreach ($shortcut in @('Stop', 'Escape')) {
        Fill 'Message' 'type stopped fixture'
        Press 'Send message'
        $null = Wait-For 'inline approval pending' { Named $window 'Approve' }
        $null = Wait-For 'approval countdown visible' {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -match '^Approval expires in [1-9][0-9]?s$' } |
                Select-Object -First 1
        }
        Write-Host 'Approval countdown: visible while confirmation is pending'
        if ($shortcut -eq 'Stop') { Save-FinalScreen 'approval' }
        & "$PSScriptRoot/windows-sendinput.ps1" $shortcut
        $null = Wait-For 'approval revoked and task marked stopped' {
            -not (Named $window 'Approve') -and (Named $window 'Stopped. Any completed action is not undone.')
        }
        if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'WAV verified') { throw 'Stopped action changed the scratch document' }
        Write-Host "SendInput ${shortcut}: pending action revoked"
        if ($shortcut -eq 'Stop' -and $Early -and $FinalScreenshots) {
            $null = Wait-For 'resumable task' { Named $window 'Continue interrupted task' }
            Press 'Continue interrupted task'
            $null = Wait-For 'resumed task needs new approval' { Named $window 'Approve' }
            if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'WAV verified') { throw 'Continuing reused an old approval' }
            Press 'Reject'
            Write-Host 'Continue: replanned the interrupted task with a fresh approval and no automatic write'
        }
    }
    Fill 'Message' 'type stopped fixture'
    Press 'Send message'
    $null = Wait-For 'expired approval disables Approve' {
        $approve = Named $window 'Approve' ([Windows.Automation.ControlType]::Button)
        $approve -and -not $approve.Current.IsEnabled -and (Named $window 'Approval expired')
    } 35
    if ([ShortcutWindow]::ReadEditor($editorControl) -ne 'WAV verified') { throw 'Expired action changed the scratch document' }
    Write-Host 'Approval countdown: expiry disables Approve without writing'
} finally {
    if ($talk -and -not $talk.HasExited) { $talk.WaitForExit() }
    $panel, $mock, $editor | Where-Object { $_ } | Stop-Process -ErrorAction SilentlyContinue
    Remove-Item Env:OPENSKYDIVE_TEST_WAV, Env:WEBVIEW2_USER_DATA_FOLDER -ErrorAction SilentlyContinue
    if ($env:OPENSKYDIVE_TEST_POLICY_FILE) {
        Remove-Item -LiteralPath $env:OPENSKYDIVE_TEST_POLICY_FILE -ErrorAction SilentlyContinue
        Remove-Item Env:OPENSKYDIVE_TEST_POLICY_FILE
    }
}
