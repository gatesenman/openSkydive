param(
    [ValidateSet('Summon','Talk','Stop','Escape')][string]$Shortcut,
    [int]$TalkMilliseconds = 3000
)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class ShortcutInput {
    [StructLayout(LayoutKind.Sequential)]
    struct Mouse { public int x, y; public uint data, flags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)]
    struct Keyboard { public ushort key, scan; public uint flags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Explicit)]
    struct Data {
        [FieldOffset(0)] public Mouse mouse;
        [FieldOffset(0)] public Keyboard keyboard;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint type; public Data data; }
    [DllImport("user32.dll", SetLastError=true)]
    static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool SetCursorPos(int x, int y);
    public static void Key(ushort key, bool up) {
        var input = new Input { type = 1, data = new Data {
            keyboard = new Keyboard { key = key, flags = up ? 2u : 0u }
        }};
        if (SendInput(1, new[] {input}, Marshal.SizeOf(typeof(Input))) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }
    public static void Click(int x, int y) {
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        var down = new Input { type = 0, data = new Data { mouse = new Mouse { flags = 2 } }};
        var up = new Input { type = 0, data = new Data { mouse = new Mouse { flags = 4 } }};
        if (SendInput(2, new[] {down, up}, Marshal.SizeOf(typeof(Input))) != 2)
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }
}
'@
if (-not $Shortcut) { return }
$keys = switch ($Shortcut) {
    Summon { 0x11; 0x10; 0x20 }
    Talk { 0x11; 0x20 }
    Stop { 0x11; 0x10; 0x08 }
    Escape { 0x1B }
}
function Press-Keys {
    $held = @()
    try {
        foreach ($key in $keys) { [ShortcutInput]::Key($key, $false); $held += $key }
        if ($Shortcut -eq 'Talk') { Start-Sleep -Milliseconds $TalkMilliseconds }
        else { Start-Sleep -Milliseconds 120 }
    } finally {
        for ($i = $held.Count - 1; $i -ge 0; $i--) { [ShortcutInput]::Key($held[$i], $true) }
    }
}
Press-Keys
if ($Shortcut -eq 'Escape') { Start-Sleep -Milliseconds 120; Press-Keys }
Start-Sleep -Milliseconds 120
