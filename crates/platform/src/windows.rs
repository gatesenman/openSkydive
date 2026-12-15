use super::*;
use ::windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound},
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_NAME_FORMAT,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{BOOL, BSTR, PWSTR},
};
use anyhow::{Context, ensure};
use skydive_protocol::{Action, Element};
use std::{ffi::c_void, sync::atomic::Ordering};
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

fn selected(id: &str) -> Result<(HWND, u32, Process, RECT)> {
    let (handle, _) = id.split_once(':').context("Invalid window ID")?;
    let hwnd = HWND(handle.parse::<usize>()? as *mut c_void);
    ensure!(
        unsafe {
            IsWindow(Some(hwnd)).as_bool()
                && IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
        },
        "Target must be open and visible"
    );
    let (actual, pid, process) = identity(hwnd)?;
    ensure!(actual == id, "Window identity changed; select it again");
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

fn entries(uia: &IUIAutomation, hwnd: HWND, pid: u32, window: RECT) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    unsafe {
        let root = uia.ElementFromHandle(hwnd)?;
        let walker = uia.ControlViewWalker()?;
        let first = walker.GetFirstChildElement(&root)?;
        let mut queue = vec![first];
        for _ in 0..300 {
            let Some(node) = queue.pop() else { break };
            if let Ok(sibling) = walker.GetNextSiblingElement(&node) {
                queue.push(sibling);
            }
            if node.CurrentProcessId().ok().map(|id| id as u32) != Some(pid)
                || !node.CurrentIsPassword().is_ok_and(|flag| !flag.as_bool())
            {
                continue;
            }
            if let Ok(child) = walker.GetFirstChildElement(&node) {
                queue.push(child);
            }
            if entries.len() >= 128 {
                break;
            }
            let (Ok(id), Ok(bounds), Ok(control)) = (
                runtime_id(&node),
                node.CurrentBoundingRectangle(),
                node.CurrentControlType(),
            ) else {
                continue;
            };
            let Some(rect) = rect_for(bounds, window) else {
                continue;
            };
            let is_editor =
                control == UIA_EditControlTypeId || control == UIA_DocumentControlTypeId;
            let value = if is_editor
                && node
                    .CurrentIsEnabled()
                    .is_ok_and(|enabled| enabled.as_bool())
            {
                node.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok()
                    .filter(|p| {
                        p.CurrentIsReadOnly()
                            .is_ok_and(|read_only| !read_only.as_bool())
                    })
            } else {
                None
            };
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
            if !is_editor && label.is_empty() {
                continue;
            }
            let text = value.as_ref().and_then(|p| {
                let text = p.CurrentValue().ok()?.to_string();
                (text.chars().count() <= 8192).then_some(text)
            });
            entries.push(Entry {
                element: Element {
                    id,
                    label,
                    editable: text.is_some(),
                    rect,
                    value: text,
                },
                value,
            });
        }
    }
    Ok(entries)
}

fn automation() -> Result<IUIAutomation> {
    Ok(unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)? })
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
        Some(super::capture::jpeg(hwnd, rect.width, rect.height)?)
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

fn is_notepad(process: &Process) -> Result<bool> {
    let mut path = [0u16; 32768];
    let mut length = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_FORMAT(0),
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )?
    };
    let path = String::from_utf16_lossy(&path[..length as usize]);
    let system = std::env::var("SystemRoot").context("No Windows system directory")?;
    Ok(
        path.eq_ignore_ascii_case(&format!("{system}\\System32\\notepad.exe"))
            || path.eq_ignore_ascii_case(&format!("{system}\\notepad.exe")),
    )
}

impl Platform for Native {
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
        require_drive(approval, initial)?;
        let p = approval.proposal();
        let Action::TypeText { element, text, .. } = &p.action else {
            bail!("Preview cannot post input")
        };
        let (hwnd, pid, process, bounds) = selected(&p.window)?;
        ensure!(
            is_notepad(&process)?,
            "Drive currently supports only Windows Notepad"
        );
        let original = initial
            .elements
            .iter()
            .find(|e| &e.id == element)
            .context("Original target is missing")?;
        let _com = Apartment::enter()?;
        let uia = automation()?;
        let fresh = entries(&uia, hwnd, pid, bounds)?;
        let mut matches = fresh.iter().filter(|entry| &entry.element.id == element);
        let target = matches.next().context("Target no longer exists")?;
        ensure!(
            matches.next().is_none()
                && &target.element == original
                && target.element.value.is_some(),
            "The target changed after the preview; try again"
        );
        let pattern = target
            .value
            .as_ref()
            .context("The editor does not support safe value changes")?;
        // Use the element's native value interface; never inject global keys.
        ensure!(
            unsafe { IsWindow(Some(hwnd)).as_bool() } && identity(hwnd)?.0 == p.window,
            "Target window changed before the write"
        );
        ensure!(!stopped.load(Ordering::SeqCst), "Task was stopped");
        unsafe { pattern.SetValue(&BSTR::from(text.as_str()))? };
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
