#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod perception;
mod voice;

use anyhow::{Context, Result};
use openskydive_desktop::{Provider, Settings, brain_link::BrainClient};
use perception::Perception;
use serde::Serialize;
use skydive_brain::{Pending, Run, Step};
use skydive_platform::{Native, Platform, Window};
use skydive_protocol::{Action, Observation, Request, Status, Update};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

#[derive(Default)]
struct Session(Mutex<Option<Arc<Task>>>, Mutex<()>);

#[derive(Default)]
struct Task {
    stopped: AtomicBool,
    cancelled: tokio::sync::Notify,
    pending: Mutex<Option<(Pending, Observation, Flow)>>,
}

impl Task {
    fn cancel(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.cancelled.notify_waiters();
    }

    async fn until_cancelled<T>(&self, future: impl std::future::Future<Output = T>) -> Option<T> {
        let cancelled = self.cancelled.notified();
        if self.stopped.load(Ordering::SeqCst) {
            return None;
        }
        tokio::select! {
            biased;
            _ = cancelled => None,
            result = future => Some(result),
        }
    }
}

struct Flow {
    run: Run,
    planner: Arc<BrainClient>,
    live: bool,
    share_image: bool,
    show_image: bool,
}

#[derive(Serialize)]
struct PresentedUpdate {
    #[serde(flatten)]
    update: Update,
    element_label: Option<String>,
    thumbnail: Option<String>,
    receipt: Option<ActionReceipt>,
    warning: Option<String>,
}

#[derive(Serialize)]
struct ActionReceipt {
    status: Status,
    thumbnail: Option<String>,
}

impl PresentedUpdate {
    fn new(update: Update) -> Self {
        Self {
            update,
            element_label: None,
            thumbnail: None,
            receipt: None,
            warning: None,
        }
    }
}

fn require_main(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("Only the main panel can run this command".into())
    }
}

fn error(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[tauri::command]
async fn list_windows(window: WebviewWindow) -> Result<Vec<Window>, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(|| Native.windows())
        .await
        .map_err(error)?
        .map_err(error)
}

#[tauri::command]
async fn save_key(window: WebviewWindow, settings: Settings, key: String) -> Result<(), String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let entry = settings.entry().map_err(error)?;
        let result = if key.is_empty() {
            entry.delete_credential()
        } else {
            entry.set_password(&key)
        };
        match result {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) if key.is_empty() => Ok(()),
            Err(_) => Err("Cannot update the OS keychain".into()),
        }
    })
    .await
    .map_err(error)?
}

fn dismiss(app: &AppHandle) {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.hide();
    }
}

fn stop_current(app: &AppHandle) {
    let state = app.state::<Session>();
    if let Some(task) = state.0.lock().unwrap().take() {
        task.cancel();
    }
    dismiss(app);
    app.state::<voice::Voice>().stop();
    app.state::<voice::Speaker>().stop();
    app.state::<Perception>().stop(None);
    let _ = app.emit_to("main", "task-stopped", ());
}

#[tauri::command]
fn start_watching(window: WebviewWindow, app: AppHandle, target: String) -> Result<u64, String> {
    require_main(&window)?;
    Ok(app.state::<Perception>().start(target))
}

#[tauri::command]
async fn next_watching_frame(
    window: WebviewWindow,
    app: AppHandle,
    generation: u64,
) -> Result<Option<String>, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let capture_started = Instant::now();
        let frame = app.state::<Perception>().sample(generation, |target| {
            Native.capture_window(target).map_err(error)
        })?;
        if frame.is_some() {
            trace_latency("capture_to_preview_reply", capture_started);
        }
        Ok(frame)
    })
    .await
    .map_err(error)?
}

fn trace_latency(stage: &str, started: Instant) {
    #[cfg(debug_assertions)]
    eprintln!(
        "openskydive.latency {stage}_ms={:.2}",
        started.elapsed().as_secs_f64() * 1000.
    );
    #[cfg(not(debug_assertions))]
    let _ = (stage, started);
}

#[tauri::command]
fn stop_watching(window: WebviewWindow, app: AppHandle, generation: u64) -> Result<(), String> {
    require_main(&window)?;
    app.state::<Perception>().stop(Some(generation));
    Ok(())
}

#[tauri::command]
fn stop(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    require_main(&window)?;
    stop_current(&app);
    Ok(())
}

fn observe_for_panel(target: &str, show_image: bool, share_image: bool) -> Result<Observation> {
    Native
        .observe(target, show_image || share_image)
        .or_else(|error| {
            if show_image && !share_image {
                Native.observe(target, false)
            } else {
                Err(error)
            }
        })
}

fn panel_thumbnail(
    observation: &mut Observation,
    show_image: bool,
    share_image: bool,
) -> Option<String> {
    if share_image {
        show_image.then(|| observation.jpeg.clone()).flatten()
    } else {
        observation.jpeg.take().filter(|_| show_image)
    }
}

#[tauri::command]
async fn propose(
    window: WebviewWindow,
    app: AppHandle,
    request: Request,
    settings: Settings,
) -> Result<PresentedUpdate, String> {
    require_main(&window)?;
    let task = Arc::new(Task::default());
    {
        let state = app.state::<Session>();
        let mut current = state.0.lock().unwrap();
        if let Some(previous) = current.replace(task.clone()) {
            previous.cancel();
        }
        dismiss(&app);
    }
    let share_image = settings.share_image && !matches!(settings.provider, Provider::Demo);
    let live = settings.provider.is_live();
    let show_image = settings.show_image;
    let target = request.window.clone();
    let app_handle = app.clone();
    let active = task.clone();
    let observation = tauri::async_runtime::spawn_blocking(move || {
        let state = app_handle.state::<Session>();
        let _execution = state.1.lock().unwrap();
        anyhow::ensure!(!active.stopped.load(Ordering::SeqCst), "Task was stopped");
        observe_for_panel(&target, show_image, share_image)
    })
    .await
    .map_err(error)?
    .map_err(error)?;
    let planner = task
        .until_cancelled(BrainClient::spawn(settings))
        .await
        .ok_or("Task was stopped")?
        .map_err(error)?;
    let planner = Arc::new(planner);
    if live && share_image {
        if let Some(image) = observation.jpeg.as_ref() {
            planner
                .offer_live_screen(image.clone())
                .await
                .map_err(error)?;
        }
        start_live_screen(&task, &planner, request.window.clone());
    }
    advance(
        &app,
        &task,
        Flow {
            run: Run::new(request),
            planner,
            live,
            share_image,
            show_image,
        },
        observation,
        Status::Preview,
    )
    .await
}

fn start_live_screen(task: &Arc<Task>, planner: &Arc<BrainClient>, target: String) {
    let task = Arc::downgrade(task);
    let planner = Arc::downgrade(planner);
    tauri::async_runtime::spawn(async move {
        let mut ticks = tokio::time::interval(std::time::Duration::from_secs(1));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut previous = None;
        loop {
            ticks.tick().await;
            if planner.strong_count() == 0 {
                break;
            }
            let Some(task) = task.upgrade() else { break };
            let target = target.clone();
            let capture = async {
                let captured =
                    tauri::async_runtime::spawn_blocking(move || Native.capture_window(&target))
                        .await??;
                if previous.as_ref() != Some(&captured) {
                    let planner = planner.upgrade().context("Live session ended")?;
                    planner.offer_live_screen(captured.clone()).await?;
                    previous = Some(captured);
                }
                Ok::<_, anyhow::Error>(())
            };
            if !matches!(task.until_cancelled(capture).await, Some(Ok(()))) {
                break;
            }
        }
    });
}

async fn advance(
    app: &AppHandle,
    task: &Arc<Task>,
    mut flow: Flow,
    mut observation: Observation,
    status: Status,
) -> Result<PresentedUpdate, String> {
    let thumbnail = panel_thumbnail(&mut observation, flow.show_image, flow.share_image);
    if flow.live {
        observation.jpeg = None;
    }
    let step = flow.run.completed();
    let next = task
        .until_cancelled(
            flow.run
                .next(&observation, flow.planner.as_ref(), &task.stopped),
        )
        .await
        .unwrap_or(Ok(Step::Finished(Status::Stopped, None)))
        .map_err(error)?;
    let pending = match next {
        Step::Proposal(pending) => pending,
        Step::Finished(status, note) => {
            return Ok(PresentedUpdate::new(Update {
                proposal: None,
                status,
                step,
                note,
            }));
        }
    };
    let proposal = pending.proposal().clone();
    let element_label = proposal.action.element().and_then(|id| {
        observation.elements.iter().find(|e| e.id == id).map(|e| {
            if e.label.is_empty() {
                e.role.clone()
            } else {
                e.label.clone()
            }
        })
    });
    let id = proposal.window.clone();
    let rect = proposal.rect;
    let (x, y) = tauri::async_runtime::spawn_blocking(move || Native.screen_position(&id, rect))
        .await
        .map_err(error)?
        .map_err(error)?;
    let state = app.state::<Session>();
    let session = state.0.lock().unwrap();
    if task.stopped.load(Ordering::SeqCst) || session.as_ref().is_none_or(|s| !Arc::ptr_eq(s, task))
    {
        return Err("Task was stopped".into());
    }
    let overlay = app
        .get_webview_window("overlay")
        .ok_or("Highlight window is unavailable")?;
    overlay.set_ignore_cursor_events(true).map_err(error)?;
    let monitor = overlay
        .monitor_from_point(f64::from(x), f64::from(y))
        .map_err(error)?;
    let (left, above, width, height) =
        scene_bounds(x, y, rect.width, rect.height, monitor.as_ref());
    overlay
        .set_position(PhysicalPosition::new(x, y - above as i32))
        .map_err(error)?;
    overlay
        .set_size(PhysicalSize::new(width, height))
        .map_err(error)?;
    app.emit_to(
        "overlay",
        "highlight",
        SceneHighlight {
            id: &proposal.id,
            intent: proposal.action.intent(),
            rect: [
                0.0,
                f64::from(above) / f64::from(height),
                f64::from(rect.width.max(1)) / f64::from(width),
                f64::from(rect.height.max(1)) / f64::from(height),
            ],
            label_above: left,
        },
    )
    .map_err(error)?;
    overlay.show().map_err(error)?;
    if proposal.mode.accepts_input() && !matches!(proposal.action, Action::Highlight { .. }) {
        *task.pending.lock().unwrap() = Some((pending, observation, flow));
    }
    let mut presented = PresentedUpdate::new(Update {
        proposal: Some(proposal),
        status,
        step,
        note: None,
    });
    presented.element_label = element_label;
    presented.thumbnail = thumbnail;
    Ok(presented)
}

#[derive(Clone, Serialize)]
struct SceneHighlight<'a> {
    id: &'a str,
    intent: &'a str,
    rect: [f64; 4],
    label_above: bool,
}

fn scene_bounds(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    monitor: Option<&tauri::Monitor>,
) -> (bool, u32, u32, u32) {
    let scale = monitor.map_or(1.0, tauri::Monitor::scale_factor);
    let label = (58.0 * scale).round() as u32;
    let (top, right) = monitor.map_or((y, i64::from(x) + 300), |m| {
        let area = m.work_area();
        (
            area.position.y,
            i64::from(area.position.x) + i64::from(area.size.width),
        )
    });
    let above = if i64::from(y) - i64::from(top) >= i64::from(label) {
        label
    } else {
        0
    };
    let available = (right - i64::from(x)).max(0) as u32;
    let scene_width = width
        .max(1)
        .max(available.min((240.0 * scale).round() as u32));
    (
        above > 0,
        above,
        scene_width,
        height.max(1).saturating_add(label),
    )
}

fn take_pending(task: &Task, id: &str) -> Result<(Pending, Observation, Flow), String> {
    let mut pending = task.pending.lock().unwrap();
    match pending.as_ref() {
        Some((p, _, _)) if p.proposal().id == id => Ok(pending.take().unwrap()),
        Some(_) => Err("This approval is no longer current".into()),
        None => Err("No pending approval".into()),
    }
}

#[tauri::command]
fn reject(window: WebviewWindow, app: AppHandle, id: String) -> Result<(), String> {
    require_main(&window)?;
    let task = app
        .state::<Session>()
        .0
        .lock()
        .unwrap()
        .clone()
        .ok_or("No pending task")?;
    let (pending, _, mut flow) = take_pending(&task, &id)?;
    flow.run.deny(pending).map_err(error)?;
    dismiss(&app);
    Ok(())
}

#[tauri::command]
async fn approve(
    window: WebviewWindow,
    app: AppHandle,
    id: String,
) -> Result<PresentedUpdate, String> {
    require_main(&window)?;
    execute_step(app, id, true).await
}

#[tauri::command]
async fn execute_automatic(
    window: WebviewWindow,
    app: AppHandle,
    id: String,
) -> Result<PresentedUpdate, String> {
    require_main(&window)?;
    execute_step(app, id, false).await
}

async fn execute_step(
    app: AppHandle,
    id: String,
    confirmed: bool,
) -> Result<PresentedUpdate, String> {
    let task = app
        .state::<Session>()
        .0
        .lock()
        .unwrap()
        .clone()
        .ok_or("No pending task")?;
    let (pending, observation, mut flow) = take_pending(&task, &id)?;
    if task.stopped.load(Ordering::SeqCst) {
        return Ok(PresentedUpdate::new(Update {
            proposal: None,
            status: Status::Stopped,
            step: flow.run.completed(),
            note: None,
        }));
    }
    dismiss(&app);
    let app_handle = app.clone();
    let active = task.clone();
    let (flow, status, fresh, warning) =
        tauri::async_runtime::spawn_blocking(move || -> Result<_> {
            let state = app_handle.state::<Session>();
            let _execution = state.1.lock().unwrap();
            if active.stopped.load(Ordering::SeqCst) {
                return Ok((flow, Status::Stopped, None, None));
            }
            let gate_started = Instant::now();
            let approval = if confirmed {
                pending.approve(&id, gate_started)?
            } else {
                pending.authorize_automatic(&id, gate_started)?
            };
            trace_latency("local_gate", gate_started);
            let execution_started = Instant::now();
            let mut fresh = Native.apply(&approval, &observation, &active.stopped)?;
            trace_latency("native_execute_and_observe", execution_started);
            let status = flow.run.record(approval, &fresh)?;
            let mut warning = None;
            if !active.stopped.load(Ordering::SeqCst)
                && (flow.show_image || flow.share_image)
                && matches!(status, Status::Applied | Status::Verified)
            {
                match observe_for_panel(&fresh.window, flow.show_image, flow.share_image) {
                    Ok(with_image) => fresh = with_image,
                    Err(err) => warning = Some(err.to_string()),
                }
                trace_latency(
                    "execution_start_to_next_observation_ready",
                    execution_started,
                );
            }
            Ok((flow, status, Some(fresh), warning))
        })
        .await
        .map_err(error)?
        .map_err(error)?;
    let step = flow.run.completed();
    let finished = || {
        PresentedUpdate::new(Update {
            proposal: None,
            status,
            step,
            note: None,
        })
    };
    let thumbnail = fresh
        .as_ref()
        .and_then(|obs| obs.jpeg.clone())
        .filter(|_| flow.show_image);
    let mut presented = match (fresh, warning) {
        (_, Some(warning)) => PresentedUpdate {
            warning: Some(warning),
            ..finished()
        },
        (Some(fresh), None) => advance(&app, &task, flow, fresh, status)
            .await
            .unwrap_or_else(|warning| PresentedUpdate {
                warning: Some(warning),
                ..finished()
            }),
        (None, None) => finished(),
    };
    presented.receipt = Some(ActionReceipt { status, thumbnail });
    Ok(presented)
}

#[tauri::command]
async fn reobserve(window: WebviewWindow, target: String) -> Result<usize, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        Native.observe(&target, false).map(|o| o.elements.len())
    })
    .await
    .map_err(error)?
    .map_err(error)
}

#[cfg(windows)]
fn watch_escape(app: AppHandle) {
    use std::time::Duration;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT, VK_SPACE,
    };
    std::thread::spawn(move || {
        let mut held = false;
        let mut talking = false;
        let mut first: Option<Instant> = None;
        loop {
            let key_down = |key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe {
                GetAsyncKeyState(i32::from(key.0)) < 0
            };
            let push = key_down(VK_CONTROL)
                && key_down(VK_SPACE)
                && !key_down(VK_SHIFT)
                && !key_down(VK_MENU);
            if talking != push {
                talking = push;
                let _ = app.emit_to("main", "voice-hotkey", push);
            }
            let down = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0;
            if down && !held {
                if first
                    .take()
                    .is_some_and(|time| time.elapsed() <= Duration::from_millis(500))
                {
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || stop_current(&handle));
                } else {
                    first = Some(Instant::now());
                }
            }
            held = down;
            std::thread::sleep(Duration::from_millis(15));
        }
    });
}

fn main() {
    tauri::Builder::default()
        .manage(Session::default())
        .manage(Perception::default())
        .manage(voice::Voice::default())
        .manage(voice::Speaker::default())
        .invoke_handler(tauri::generate_handler![
            list_windows,
            save_key,
            stop,
            propose,
            approve,
            execute_automatic,
            voice::voice_start,
            voice::voice_finish,
            voice::speak_reply,
            reject,
            reobserve,
            start_watching,
            next_watching_frame,
            stop_watching
        ])
        .setup(|app| {
            if let Some(overlay) = app.get_webview_window("overlay") {
                overlay.set_ignore_cursor_events(true)?;
            }
            let icon = app
                .default_window_icon()
                .context("Missing desktop icon")?
                .clone();
            let open = tauri::menu::MenuItem::with_id(
                app,
                "open",
                "Open openSkydive",
                true,
                None::<&str>,
            )?;
            let stop = tauri::menu::MenuItem::with_id(
                app,
                "stop",
                "Stop current task",
                true,
                None::<&str>,
            )?;
            let quit = tauri::menu::MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = tauri::menu::Menu::with_items(app, &[&open, &stop, &quit])?;
            tauri::tray::TrayIconBuilder::new()
                .icon(icon)
                .menu(&menu)
                .tooltip("openSkydive")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "stop" => stop_current(app),
                    "quit" => {
                        stop_current(app);
                        app.exit(0);
                    }
                    _ => {}
                })
                .build(app)?;
            #[cfg(windows)]
            watch_escape(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Could not run openSkydive");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancelling_a_generation_drops_in_flight_planning() {
        use std::future::poll_fn;
        use std::task::Poll;

        let task = Task::default();
        let mut polls = 0;
        let result = task
            .until_cancelled(poll_fn(|_| {
                polls += 1;
                task.cancel();
                Poll::<()>::Pending
            }))
            .await;
        assert_eq!(result, None);
        assert_eq!(polls, 1);
        assert_eq!(
            task.until_cancelled(async { panic!("Cancelled task must not plan") })
                .await,
            None::<()>
        );
    }

    #[test]
    fn chat_thumbnails_and_provider_screenshots_are_independent() {
        for show in [false, true] {
            for share in [false, true] {
                let mut observation = Observation {
                    window: "window".into(),
                    snapshot: "fresh".into(),
                    width: 100,
                    height: 80,
                    elements: vec![],
                    jpeg: Some("image".into()),
                };
                let thumbnail = panel_thumbnail(&mut observation, show, share);
                assert_eq!(thumbnail.as_deref(), show.then_some("image"));
                assert_eq!(observation.jpeg.as_deref(), share.then_some("image"));
            }
        }
    }
}
