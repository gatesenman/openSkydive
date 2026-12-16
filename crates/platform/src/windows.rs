use super::*;
use ::windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound},
            SystemInformation::GetSystemDirectoryW,
            Threading::{
                AttachThreadInput, GetCurrentThreadId, GetProcessTimes, OpenProcess,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{BOOL, BSTR, PWSTR},
};
use anyhow::{Context, ensure};
use skydive_protocol::{Action, Chord, Element, LocalApp, Mode, ScrollAxis};
use std::{ffi::c_void, sync::atomic::Ordering, thread, time::Duration};
use uuid::Uuid;

struct Process(HANDLE);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Apartment;
impl Apartment {
    fn enter() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn identity(hwnd: HWND) -> Result<(String, u32, Process)> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    ensure!(
        pid != 0 && pid != std::process::id(),
        "Target window is unavailable"
    );
    let process = Process(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)? });
    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetProcessTimes(process.0, &mut created, &mut exit, &mut kernel, &mut user)? };
    let time = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Ok((format!("{}:{pid}:{time}", hwnd.0 as usize), pid, process))
}

fn selected_handle(id: &str) -> Result<(HWND, u32, Process)> {
    let (handle, _) = id.split_once(':').context("Invalid window ID")?;
    let hwnd = HWND(handle.parse::<usize>()? as *mut c_void);
    ensure!(
        unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() },
        "Target must be open and visible"
    );
    let (actual, pid, process) = identity(hwnd)?;
    ensure!(actual == id, "Window identity changed; select it again");
    Ok((hwnd, pid, process))
}

fn selected(id: &str) -> Result<(HWND, u32, Process, RECT)> {
    let (hwnd, pid, process) = selected_handle(id)?;
    ensure!(
        !unsafe { IsIconic(hwnd).as_bool() },
        "Target must be open and visible"
    );
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect)? };
    ensure!(
        rect.right > rect.left && rect.bottom > rect.top,
        "Window has no visible size"
    );
    Ok((hwnd, pid, process, rect))
}

unsafe extern "system" fn enum_window(hwnd: HWND, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<Window>) };
    if list.len() >= 100 || !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return true.into();
    }
    let mut title = [0u16; 512];
    let count = unsafe { GetWindowTextW(hwnd, &mut title) };
    if count > 0
        && let Ok((id, _, _)) = identity(hwnd)
    {
        list.push(Window {
            id,
            title: String::from_utf16_lossy(&title[..count as usize]),
        });
    }
    true.into()
}

fn runtime_id(node: &IUIAutomationElement) -> Result<String> {
    unsafe {
        let array = node.GetRuntimeId()?;
        ensure!(!array.is_null(), "Element has no runtime identity");
        let get = || -> Result<String> {
            let start = SafeArrayGetLBound(array, 1)?;
            let end = SafeArrayGetUBound(array, 1)?;
            ensure!(
                (0..32).contains(&end.saturating_sub(start)),
                "Invalid runtime identity"
            );
            let mut parts = Vec::new();
            for index in start..=end {
                let mut value = 0i32;
                SafeArrayGetElement(array, &index, (&mut value as *mut i32).cast())?;
                parts.push(value.to_string());
            }
            Ok(parts.join("."))
        };
        let id = get();
        let _ = SafeArrayDestroy(array);
        id
    }
}

struct Entry {
    element: Element,
    node: IUIAutomationElement,
    value: Option<IUIAutomationValuePattern>,
}

fn rect_for(r: RECT, window: RECT) -> Option<Rect> {
    if r.left < window.left
        || r.top < window.top
        || r.right > window.right
        || r.bottom > window.bottom
        || r.right <= r.left
        || r.bottom <= r.top
    {
        return None;
    }
    Some(Rect {
        x: r.left.checked_sub(window.left)? as u32,
        y: r.top.checked_sub(window.top)? as u32,
        width: r.right.checked_sub(r.left)? as u32,
        height: r.bottom.checked_sub(r.top)? as u32,
    })
}

#[allow(non_upper_case_globals)]
fn entries(uia: &IUIAutomation, hwnd: HWND, pid: u32, window: RECT) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    unsafe {
        let root = uia.ElementFromHandle(hwnd)?;
        let walker = uia.ControlViewWalker()?;
        let mut queue = Vec::new();
        if let Ok(first) = walker.GetFirstChildElement(&root) {
            queue.push((first, None::<String>));
        }
        for _ in 0..300 {
            let Some((node, parent)) = queue.pop() else {
                break;
            };
            if let Ok(sibling) = walker.GetNextSiblingElement(&node) {
                queue.push((sibling, parent.clone()));
            }
            if node.CurrentProcessId().ok().map(|id| id as u32) != Some(pid)
                || !node.CurrentIsPassword().is_ok_and(|flag| !flag.as_bool())
            {
                continue;
            }
            let child = walker.GetFirstChildElement(&node).ok();
            if entries.len() >= 128 {
                break;
            }
            let data = (|| -> Result<_> {
                ensure!(!node.CurrentIsOffscreen()?.as_bool(), "Offscreen");
                let id = runtime_id(&node)?;
                let rect =
                    rect_for(node.CurrentBoundingRectangle()?, window).context("Outside frame")?;
                let control = node.CurrentControlType()?;
                let enabled = node.CurrentIsEnabled()?.as_bool();
                Ok((id, rect, control, enabled))
            })();
            let Ok((id, rect, control, enabled)) = data else {
                if let Some(child) = child {
                    queue.push((child, parent));
                }
                continue;
            };
            let is_editor =
                control == UIA_EditControlTypeId || control == UIA_DocumentControlTypeId;
            let value = node
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok();
            let writable = is_editor
                && enabled
                && value.as_ref().is_some_and(|p| {
                    p.CurrentIsReadOnly()
                        .is_ok_and(|read_only| !read_only.as_bool())
                });
            let label: String = node
                .CurrentName()
                .map(|name| name.to_string())
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect();
            let label = if is_editor && label.trim().is_empty() {
                "Editor".into()
            } else {
                label
            };
            let text = value
                .as_ref()
                .and_then(|p| {
                    let text = p.CurrentValue().ok()?.to_string();
                    (text.chars().count() <= 8192).then_some(text)
                })
                .or_else(|| {
                    if is_editor || label.is_empty() {
                        return None;
                    }
                    let legacy = node
                        .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                            UIA_LegacyIAccessiblePatternId,
                        )
                        .ok()?;
                    let text = legacy.CurrentValue().ok()?.to_string();
                    (!text.is_empty() && text.chars().count() <= 8192).then_some(text)
                });
            let interactive = enabled
                && matches!(
                    control,
                    UIA_ButtonControlTypeId
                        | UIA_HyperlinkControlTypeId
                        | UIA_MenuItemControlTypeId
                        | UIA_CheckBoxControlTypeId
                        | UIA_RadioButtonControlTypeId
                        | UIA_ListItemControlTypeId
                        | UIA_TabItemControlTypeId
                        | UIA_TreeItemControlTypeId
                        | UIA_ComboBoxControlTypeId
                );
            if !is_editor && !interactive && label.trim().is_empty() && text.is_none() {
                if let Some(child) = child {
                    queue.push((child, parent));
                }
                continue;
            }
            if let Some(child) = child {
                queue.push((child, Some(id.clone())));
            }
            let role = match control {
                UIA_ButtonControlTypeId => "button",
                UIA_EditControlTypeId => "edit",
                UIA_DocumentControlTypeId => "document",
                UIA_TextControlTypeId => "text",
                UIA_MenuItemControlTypeId => "menu_item",
                UIA_CheckBoxControlTypeId => "checkbox",
                UIA_RadioButtonControlTypeId => "radio",
                UIA_TabItemControlTypeId => "tab",
                UIA_TreeItemControlTypeId => "tree_item",
                UIA_ListItemControlTypeId => "list_item",
                UIA_ComboBoxControlTypeId => "combobox",
                UIA_HyperlinkControlTypeId => "link",
                UIA_PaneControlTypeId => "pane",
                _ => "control",
            }
            .to_owned();
            entries.push(Entry {
                element: Element {
                    id,
                    parent,
                    role,
                    label,
                    enabled,
                    editable: writable && text.is_some(),
                    rect,
                    value: text,
                },
                node,
                value,
            });
        }
    }
    Ok(entries)
}

fn automation() -> Result<IUIAutomation> {
    Ok(unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)? })
}

fn capture_window(hwnd: HWND, rect: Rect) -> Result<String> {
    super::capture::jpeg(hwnd, rect.width, rect.height)
}

fn observe(window: &str, image: bool) -> Result<Observation> {
    let (hwnd, pid, _, bounds) = selected(window)?;
    let _com = Apartment::enter()?;
    let uia = automation()?;
    let elements = entries(&uia, hwnd, pid, bounds)?
        .into_iter()
        .map(|e| e.element)
        .collect();
    let rect = rect_for(bounds, bounds).context("Invalid window size")?;
    let jpeg = if image {
        Some(capture_window(hwnd, rect)?)
    } else {
        None
    };
    Ok(Observation {
        window: window.into(),
        snapshot: Uuid::new_v4().to_string(),
        width: rect.width,
        height: rect.height,
        elements,
        jpeg,
    })
}

fn ready(stopped: &AtomicBool) -> Result<()> {
    ensure!(!stopped.load(Ordering::SeqCst), "Task was stopped");
    Ok(())
}

struct AttachedInput(u32, u32);

impl AttachedInput {
    fn foreground() -> Option<Self> {
        unsafe {
            let current = GetCurrentThreadId();
            let foreground = GetWindowThreadProcessId(GetForegroundWindow(), None);
            if foreground == 0 || current == foreground {
                return None;
            }
            let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            AttachThreadInput(current, foreground, true)
                .as_bool()
                .then_some(Self(current, foreground))
        }
    }
}

impl Drop for AttachedInput {
    fn drop(&mut self) {
        let _ = unsafe { AttachThreadInput(self.0, self.1, false) };
    }
}

fn focus(
    hwnd: HWND,
    window: &str,
    node: &IUIAutomationElement,
    stopped: &AtomicBool,
) -> Result<()> {
    let validate = || -> Result<()> {
        ready(stopped)?;
        selected_handle(window)?;
        Ok(())
    };
    let foreground =
        || -> bool { unsafe { GetForegroundWindow() == hwnd && !IsIconic(hwnd).as_bool() } };
    for (attempt, delay) in [15, 35, 70].into_iter().enumerate() {
        validate()?;
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            if !foreground() {
                let _ = node.SetFocus();
            }
            if !foreground() {
                validate()?;
                if attempt == 0 {
                    let _ = SetForegroundWindow(hwnd);
                } else {
                    if attempt == 2 {
                        let mut foreground_pid = 0;
                        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut foreground_pid));
                        if foreground_pid == std::process::id()
                            && [VK_MENU, VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
                                .into_iter()
                                .all(|key| GetAsyncKeyState(i32::from(key.0)) >= 0)
                        {
                            keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
                            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                        }
                    }
                    let _attached = AttachedInput::foreground();
                    let _ = BringWindowToTop(hwnd);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
        if !foreground() {
            thread::sleep(Duration::from_millis(delay));
        }
        validate()?;
        if foreground() {
            return Ok(());
        }
    }
    bail!("Could not focus the selected window")
}

fn pattern_action(action: &Action, entry: &Entry, stopped: &AtomicBool) -> Result<bool> {
    let node = &entry.node;
    macro_rules! pattern {
        ($interface:ty, $pattern:ident, $handle:ident => $call:expr) => {
            if let Ok($handle) = node.GetCurrentPatternAs::<$interface>($pattern) {
                ready(stopped)?;
                $call?;
                return Ok(true);
            }
        };
    }
    unsafe {
        match action {
            Action::TypeText { text, .. } | Action::SetValue { text, .. } => {
                if let Some(p) = &entry.value {
                    ensure!(!p.CurrentIsReadOnly()?.as_bool(), "Target became read-only");
                    ready(stopped)?;
                    p.SetValue(&BSTR::from(text.as_str()))?;
                    return Ok(true);
                }
            }
            Action::Click { .. } | Action::Invoke { .. } => {
                pattern!(IUIAutomationInvokePattern, UIA_InvokePatternId, p => p.Invoke());
                if node.CurrentControlType()? == UIA_MenuItemControlTypeId {
                    pattern!(IUIAutomationExpandCollapsePattern, UIA_ExpandCollapsePatternId, p => p.Expand());
                }
                pattern!(IUIAutomationTogglePattern, UIA_TogglePatternId, p => p.Toggle());
                pattern!(IUIAutomationSelectionItemPattern, UIA_SelectionItemPatternId, p => p.Select());
            }
            Action::Select { .. } => {
                pattern!(IUIAutomationSelectionItemPattern, UIA_SelectionItemPatternId, p => p.Select());
            }
            Action::KeyChord { chord, .. }
                if chord.ctrl
                    && !chord.alt
                    && !chord.shift
                    && chord.key == "a"
                    && matches!(entry.element.role.as_str(), "edit" | "document") =>
            {
                if let Ok(text) =
                    node.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                    && text.SupportedTextSelection()? != SupportedTextSelection_None
                {
                    let range = text.DocumentRange()?;
                    ready(stopped)?;
                    range.Select()?;
                    return Ok(true);
                }
            }
            Action::Expand { expanded, .. } => {
                pattern!(IUIAutomationExpandCollapsePattern, UIA_ExpandCollapsePatternId, p =>
                    if *expanded { p.Expand() } else { p.Collapse() });
            }
            Action::Scroll { axis, steps, .. } => {
                if let Ok(scroll) =
                    node.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
                {
                    let horizontal = *axis == ScrollAxis::Horizontal;
                    let scrollable = if horizontal {
                        scroll.CurrentHorizontallyScrollable()?
                    } else {
                        scroll.CurrentVerticallyScrollable()?
                    };
                    if scrollable.as_bool() {
                        let amount = if *steps > 0 {
                            ScrollAmount_SmallIncrement
                        } else {
                            ScrollAmount_SmallDecrement
                        };
                        let (x, y) = if horizontal {
                            (amount, ScrollAmount_NoAmount)
                        } else {
                            (ScrollAmount_NoAmount, amount)
                        };
                        for _ in 0..steps.unsigned_abs() {
                            ready(stopped)?;
                            scroll.Scroll(x, y)?;
                        }
                        return Ok(true);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(false)
}

fn key_chord(
    input: &mut enigo::Enigo,
    chord: &Chord,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    use enigo::{Direction::*, Key, Keyboard};
    let key = match chord.key.as_str() {
        "enter" => Key::Return,
        "escape" => Key::Escape,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "space" => Key::Space,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        ascii if ascii.len() == 1 && ascii.as_bytes()[0].is_ascii_alphanumeric() => {
            Key::Other(u32::from(ascii.as_bytes()[0].to_ascii_uppercase()))
        }
        _ => bail!("Unsupported key"),
    };
    let mut pressed = Vec::new();
    let result = (|| -> Result<()> {
        for (enabled, modifier) in [
            (chord.ctrl, Key::Control),
            (chord.alt, Key::Alt),
            (chord.shift, Key::Shift),
        ] {
            if enabled {
                check()?;
                input.key(modifier, Press)?;
                pressed.push(modifier);
            }
        }
        check()?;
        input.key(key, Click)?;
        Ok(())
    })();
    let mut released = Ok(());
    for modifier in pressed.into_iter().rev() {
        if let Err(err) = input.key(modifier, Release) {
            released = Err(err.into());
        }
    }
    result.and(released)
}

fn fallback(
    action: &Action,
    target: &Entry,
    uia: &IUIAutomation,
    hwnd: HWND,
    window: &str,
    bounds: RECT,
    stopped: &AtomicBool,
) -> Result<()> {
    use enigo::{Axis, Button, Coordinate, Direction, Enigo, Mouse, Settings};
    let keyboard = matches!(action, Action::KeyChord { .. });
    ensure!(
        keyboard
            || matches!(
                action,
                Action::Click { .. }
                    | Action::Invoke { .. }
                    | Action::DoubleClick { .. }
                    | Action::Select { .. }
                    | Action::Scroll { .. }
            ),
        "The selected element does not expose the required accessibility pattern"
    );
    let check = || -> Result<()> {
        ready(stopped)?;
        ensure!(
            unsafe { GetForegroundWindow() } == hwnd && identity(hwnd)?.0 == window,
            "Selected window lost focus"
        );
        ensure!(
            unsafe {
                !target.node.CurrentIsPassword()?.as_bool()
                    && target.node.CurrentIsEnabled()?.as_bool()
                    && !target.node.CurrentIsOffscreen()?.as_bool()
            } && rect_for(unsafe { target.node.CurrentBoundingRectangle()? }, bounds)
                == Some(target.element.rect),
            "The approved target changed before input"
        );
        Ok(())
    };
    let focus_node = if keyboard {
        target.node.clone()
    } else {
        unsafe { uia.ElementFromHandle(hwnd)? }
    };
    focus(hwnd, window, &focus_node, stopped)?;
    check()?;
    let mut input = Enigo::new(&Settings::default())?;
    if let Action::KeyChord { chord, .. } = action {
        unsafe { target.node.SetFocus()? };
        return key_chord(&mut input, chord, || {
            check()?;
            let focused = unsafe { uia.GetFocusedElement()? };
            ensure!(
                unsafe { uia.CompareElements(&target.node, &focused)?.as_bool() },
                "Selected element lost keyboard focus"
            );
            Ok(())
        });
    }
    let r = target.element.rect;
    let point = POINT {
        x: bounds.left + i32::try_from(r.x + r.width / 2)?,
        y: bounds.top + i32::try_from(r.y + r.height / 2)?,
    };
    let hit_test = || -> Result<()> {
        check()?;
        ensure!(
            unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) } == hwnd,
            "Target is obscured by another window"
        );
        let actual = unsafe { uia.ElementFromPoint(point)? };
        ensure!(
            unsafe { uia.CompareElements(&target.node, &actual)?.as_bool() },
            "The element center is obscured or no longer belongs to the approved control"
        );
        Ok(())
    };
    hit_test()?;
    input.move_mouse(point.x, point.y, Coordinate::Abs)?;
    hit_test()?;
    match action {
        Action::Scroll { axis, steps, .. } => input.scroll(
            i32::from(*steps),
            if *axis == ScrollAxis::Horizontal {
                Axis::Horizontal
            } else {
                Axis::Vertical
            },
        )?,
        Action::DoubleClick { .. } => {
            input.button(Button::Left, Direction::Click)?;
            hit_test()?;
            input.button(Button::Left, Direction::Click)?;
        }
        _ => input.button(Button::Left, Direction::Click)?,
    }
    Ok(())
}

impl Platform for Native {
    fn application_id(&self, window: &str) -> Result<String> {
        let (_, _, process) = selected_handle(window)?;
        let mut image = vec![0u16; 32_768];
        let mut size = image.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                PWSTR(image.as_mut_ptr()),
                &mut size,
            )?;
        }
        ensure!(size > 0, "Target process has no executable path");
        Ok(String::from_utf16(&image[..size as usize])?.to_lowercase())
    }

    fn capture_window(&self, window: &str) -> Result<String> {
        let (hwnd, _, _, bounds) = selected(window)?;
        let rect = rect_for(bounds, bounds).context("Invalid window size")?;
        let jpeg = capture_window(hwnd, rect)?;
        selected_handle(window)?;
        Ok(jpeg)
    }

    fn windows(&self) -> Result<Vec<Window>> {
        let mut list: Vec<Window> = Vec::new();
        unsafe {
            EnumWindows(
                Some(enum_window),
                LPARAM((&mut list as *mut Vec<Window>) as isize),
            )?
        };
        list.sort_by(|a, b| a.title.cmp(&b.title));
        Ok(list)
    }

    fn observe(&self, window: &str, image: bool) -> Result<Observation> {
        observe(window, image)
    }

    fn apply(
        &self,
        approval: &Approved,
        initial: &Observation,
        stopped: &AtomicBool,
    ) -> Result<Observation> {
        require_input_approval(approval, initial)?;
        let p = approval.proposal();
        let background = p.mode == Mode::Background;
        ensure!(
            !background || p.action.supports_background(),
            "This action needs Drive; Background uses accessibility without injecting input"
        );
        ready(stopped)?;
        match p.action {
            Action::Highlight { .. } => bail!("Preview cannot post input"),
            Action::FocusWindow { .. } => {
                let (hwnd, _, _) = selected_handle(&p.window)?;
                let _com = Apartment::enter()?;
                let root = unsafe { automation()?.ElementFromHandle(hwnd)? };
                focus(hwnd, &p.window, &root, stopped)?;
                return observe(&p.window, false);
            }
            Action::LaunchApp { app, .. } => {
                selected(&p.window)?;
                let executable = match app {
                    LocalApp::Calculator => "calc.exe",
                    LocalApp::Notepad => "notepad.exe",
                };
                use std::os::windows::ffi::OsStringExt;
                let mut directory = [0_u16; 512];
                let length = unsafe { GetSystemDirectoryW(Some(&mut directory)) } as usize;
                ensure!(
                    length > 0 && length < directory.len(),
                    "Windows system directory unavailable"
                );
                let executable =
                    std::path::PathBuf::from(std::ffi::OsString::from_wide(&directory[..length]))
                        .join(executable);
                ready(stopped)?;
                std::process::Command::new(executable).spawn()?;
                return observe(&p.window, false);
            }
            _ => {}
        }
        let (hwnd, pid, _, bounds) = selected(&p.window)?;
        let element = p
            .action
            .element()
            .context("Action has no approved target")?;
        let original = initial
            .elements
            .iter()
            .find(|e| e.id == element)
            .context("Original target is missing")?;
        let _com = Apartment::enter()?;
        let uia = automation()?;
        let fresh = entries(&uia, hwnd, pid, bounds)?;
        let mut matches = fresh.iter().filter(|entry| entry.element.id == element);
        let target = matches.next().context("Target no longer exists")?;
        ensure!(
            matches.next().is_none()
                && &target.element == original
                && unsafe {
                    target.node.CurrentIsEnabled()?.as_bool()
                        && !target.node.CurrentIsPassword()?.as_bool()
                        && !target.node.CurrentIsOffscreen()?.as_bool()
                },
            "The target changed after the preview; try again"
        );
        ensure!(
            unsafe { IsWindow(Some(hwnd)).as_bool() } && identity(hwnd)?.0 == p.window,
            "Target window changed before the write"
        );
        ready(stopped)?;
        if !pattern_action(&p.action, target, stopped)? {
            ensure!(
                !background,
                "Target does not support this action in Background mode"
            );
            fallback(&p.action, target, &uia, hwnd, &p.window, bounds, stopped)?;
        }
        observe(&p.window, false)
    }

    fn screen_position(&self, window: &str, rect: Rect) -> Result<(i32, i32)> {
        let (_, _, _, bounds) = selected(window)?;
        let frame = rect_for(bounds, bounds).context("Invalid window size")?;
        ensure!(
            rect.x
                .checked_add(rect.width)
                .is_some_and(|x| x <= frame.width)
                && rect
                    .y
                    .checked_add(rect.height)
                    .is_some_and(|y| y <= frame.height),
            "Highlight no longer fits the selected window"
        );
        Ok((
            bounds
                .left
                .checked_add(i32::try_from(rect.x)?)
                .context("Invalid x coordinate")?,
            bounds
                .top
                .checked_add(i32::try_from(rect.y)?)
                .context("Invalid y coordinate")?,
        ))
    }
}
