use crate::{Session, stop_current};
use std::{cell::RefCell, sync::atomic::Ordering};
use tauri::{AppHandle, Manager};
use windows::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::VK_ESCAPE,
        WindowsAndMessaging::{
            CallNextHookEx, GA_ROOT, GetAncestor, GetForegroundWindow, GetMessageW, HC_ACTION,
            KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, LLMHF_INJECTED,
            LLMHF_LOWER_IL_INJECTED, MSG, MSLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx,
            WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_SYSKEYDOWN, WindowFromPoint,
        },
    },
};

struct Watch {
    app: AppHandle,
    panel: isize,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

pub(crate) fn watch(app: AppHandle, panel: isize) {
    std::thread::spawn(move || {
        WATCH.set(Some(Watch { app, panel }));
        if let Err(error) = unsafe { message_loop() } {
            eprintln!("Windows input takeover is unavailable: {error}");
        }
    });
}

unsafe fn message_loop() -> windows::core::Result<()> {
    let module = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    let keys = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), Some(module), 0)? };
    let mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(pointer), Some(module), 0) };
    let mouse = match mouse {
        Ok(mouse) => mouse,
        Err(error) => {
            let _ = unsafe { UnhookWindowsHookEx(keys) };
            return Err(error);
        }
    };
    let mut message = MSG::default();
    let result = loop {
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            0 => break Ok(()),
            -1 => break Err(windows::core::Error::from_thread()),
            _ => {}
        }
    };
    let _ = unsafe { UnhookWindowsHookEx(mouse) };
    let _ = unsafe { UnhookWindowsHookEx(keys) };
    result
}

fn keyboard_takeover(message: u32, key: u32, flags: u32) -> bool {
    matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN)
        && key != u32::from(VK_ESCAPE.0)
        && flags & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED.0) == 0
}

fn mouse_takeover(flags: u32) -> bool {
    flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) == 0
}

unsafe extern "system" fn keyboard(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
        if keyboard_takeover(message.0 as u32, event.vkCode, event.flags.0) {
            takeover(unsafe { GetForegroundWindow() });
        }
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

unsafe extern "system" fn pointer(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = unsafe { &*(data.0 as *const MSLLHOOKSTRUCT) };
        if mouse_takeover(event.flags) {
            takeover(unsafe { WindowFromPoint(event.pt) });
        }
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

fn takeover(window: HWND) {
    WATCH.with_borrow(|watch| {
        let Some(watch) = watch else { return };
        let root = unsafe { GetAncestor(window, GA_ROOT) };
        if window.0 as isize == watch.panel || root.0 as isize == watch.panel {
            return;
        }
        let session = watch.app.state::<Session>();
        let Ok(current) = session.0.try_lock() else {
            return;
        };
        let Some(task) = current
            .as_ref()
            .filter(|task| task.takeover.swap(false, Ordering::AcqRel))
        else {
            return;
        };
        task.cancel();
        let task = task.clone();
        drop(current);
        let app = watch.app.clone();
        let _ = watch.app.run_on_main_thread(move || {
            let session = app.state::<Session>();
            let current = session.0.lock().is_ok_and(|current| {
                current
                    .as_ref()
                    .is_some_and(|active| std::sync::Arc::ptr_eq(active, &task))
            });
            if current {
                stop_current(&app);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::WM_KEYUP;

    #[test]
    fn only_physical_input_triggers_takeover_and_escape_remains_a_shortcut() {
        assert!(keyboard_takeover(WM_KEYDOWN, 0x41, 0));
        assert!(!keyboard_takeover(WM_KEYUP, 0x41, 0));
        assert!(!keyboard_takeover(WM_KEYDOWN, u32::from(VK_ESCAPE.0), 0));
        assert!(!keyboard_takeover(WM_KEYDOWN, 0x41, LLKHF_INJECTED.0));
        assert!(!keyboard_takeover(
            WM_KEYDOWN,
            0x41,
            LLKHF_LOWER_IL_INJECTED.0
        ));
        assert!(mouse_takeover(0));
        assert!(!mouse_takeover(LLMHF_INJECTED));
        assert!(!mouse_takeover(LLMHF_LOWER_IL_INJECTED));
    }
}
