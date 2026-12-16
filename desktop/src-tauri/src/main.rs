#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod input_takeover;
mod local_setup;
mod offline_voice;
mod perception;
mod policy;
mod voice;

use anyhow::{Context, Result};
use openskydive_desktop::{
    Provider, Settings,
    brain_link::{BrainClient, LiveEvent},
    model_catalog::{self, CatalogError},
};
use perception::Perception;
use serde::{Deserialize, Serialize};
use skydive_brain::{Pending, Run, Step};
use skydive_platform::{Inspection, Native, Platform, Window};
use skydive_protocol::{Action, Observation, Request, Status, Update};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Default)]
struct Session(Mutex<Option<Arc<Task>>>, Mutex<()>, Mutex<Option<Run>>);

#[derive(Default)]
struct OverlayReady {
    ready: AtomicBool,
    changed: tokio::sync::Notify,
}

impl OverlayReady {
    async fn wait(&self) {
        let changed = self.changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        if !self.ready.load(Ordering::Acquire) {
            changed.await;
        }
    }
}

#[derive(Default)]
struct Task {
    stopped: Arc<AtomicBool>,
    takeover: AtomicBool,
    cancelled: tokio::sync::Notify,
    pending: Mutex<Option<PendingStep>>,
    companion: Mutex<Option<(String, oneshot::Sender<()>)>>,
    live_mute: Mutex<Option<watch::Sender<bool>>>,
    speech_start: Mutex<Option<Instant>>,
    checkpoint: Mutex<Option<Run>>,
}

struct PendingStep {
    pending: Pending,
    observation: Observation,
    flow: Flow,
    arrival: oneshot::Receiver<()>,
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
            result = future => (!self.stopped.load(Ordering::SeqCst)).then_some(result),
        }
    }
}

struct Flow {
    run: Run,
    planner: Arc<BrainClient>,
    live: bool,
    _audio: Option<LiveAudio>,
    share_image: bool,
    show_image: bool,
}

struct LiveAudio(tauri::async_runtime::JoinHandle<()>);

impl Drop for LiveAudio {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Serialize)]
struct PresentedUpdate {
    #[serde(flatten)]
    update: Update,
    element_label: Option<String>,
    thumbnail: Option<String>,
    receipt: Option<ActionReceipt>,
    warning: Option<String>,
    approval_deadline_ms: Option<u64>,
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
            approval_deadline_ms: None,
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
    tauri::async_runtime::spawn_blocking(move || settings.save_key(key.trim()))
        .await
        .map_err(error)?
        .map_err(|_| "Cannot update the OS keychain".into())
}

#[tauri::command]
async fn provider_has_key(window: WebviewWindow, settings: Settings) -> Result<bool, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || settings.has_key())
        .await
        .map_err(error)?
        .map_err(|_| "Cannot read the OS keychain".into())
}

#[tauri::command]
async fn provider_models(
    window: WebviewWindow,
    settings: Settings,
    test: bool,
) -> Result<Vec<String>, CatalogError> {
    require_main(&window).map_err(|_| CatalogError::Unavailable)?;
    model_catalog::models(settings, test).await
}

#[tauri::command]
async fn check_brain(window: WebviewWindow, mut settings: Settings) -> Result<(), String> {
    require_main(&window)?;
    settings.provider = Provider::Demo;
    settings.endpoint.clear();
    settings.model.clear();
    settings.share_image = false;
    BrainClient::spawn(settings)
        .await
        .map(drop)
        .map_err(|_| "Local brain is not reachable".into())
}

#[tauri::command]
fn open_provider_key_page(window: WebviewWindow, provider: Provider) -> Result<(), String> {
    require_main(&window)?;
    let url = match provider {
        Provider::OpenRouter => "https://openrouter.ai/keys",
        Provider::OpenAi | Provider::OpenAiResponses | Provider::OpenAiRealtime => {
            "https://platform.openai.com/api-keys"
        }
        Provider::Anthropic => "https://console.anthropic.com/settings/keys",
        Provider::Gemini | Provider::GeminiComputerUse | Provider::GeminiLive => {
            "https://aistudio.google.com/apikey"
        }
        Provider::Qwen | Provider::QwenOmni => "https://modelstudio.console.alibabacloud.com/",
        Provider::DeepSeek => "https://platform.deepseek.com/api_keys",
        Provider::Moonshot => "https://platform.moonshot.cn/console/api-keys",
        Provider::Zhipu => "https://open.bigmodel.cn/usercenter/apikeys",
        Provider::SiliconFlow => "https://cloud.siliconflow.cn/account/ak",
        _ => return Err("No key page for this provider".into()),
    };
    let command = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(command)
        .arg(url)
        .spawn()
        .map(drop)
        .map_err(error)
}

fn dismiss(app: &AppHandle) {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.hide();
    }
}

fn stop_current(app: &AppHandle) {
    end_current(app, true);
}

fn end_current(app: &AppHandle, resumable: bool) {
    let state = app.state::<Session>();
    let mut current = state.0.lock().unwrap();
    let mut saved = state.2.lock().unwrap();
    if let Some(task) = current.take() {
        task.cancel();
        let checkpoint = task.checkpoint.lock().unwrap().take();
        *saved = if resumable { checkpoint } else { None };
    } else if !resumable {
        *saved = None;
    }
    let available = saved.is_some();
    drop(saved);
    drop(current);
    dismiss(app);
    app.state::<voice::Voice>().stop();
    app.state::<voice::Speaker>().stop();
    app.state::<Perception>().stop(None);
    let _ = app.emit_to("main", "task-stopped", available);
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

#[derive(Clone, Serialize)]
struct LatencySample {
    stage: &'static str,
    ms: u64,
}

fn report_latency(app: &AppHandle, stage: &'static str, start: Instant, end: Instant) {
    if let Some(elapsed) = end.checked_duration_since(start) {
        let _ = app.emit_to(
            "main",
            "task-latency",
            LatencySample {
                stage,
                ms: elapsed.as_millis() as u64,
            },
        );
    }
}

#[tauri::command]
fn stop_watching(window: WebviewWindow, app: AppHandle, generation: u64) -> Result<(), String> {
    require_main(&window)?;
    app.state::<Perception>().stop(Some(generation));
    Ok(())
}

#[tauri::command]
fn stop(window: WebviewWindow, app: AppHandle, discard: Option<bool>) -> Result<(), String> {
    require_main(&window)?;
    end_current(&app, !discard.unwrap_or(false));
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
    live_mic: Option<bool>,
    listen_first: Option<bool>,
    voice_capture: Option<u64>,
) -> Result<PresentedUpdate, String> {
    require_main(&window)?;
    start_run(
        app,
        Run::new(request),
        settings,
        live_mic,
        listen_first,
        voice_capture,
        false,
    )
    .await
}

#[tauri::command]
async fn continue_task(
    window: WebviewWindow,
    app: AppHandle,
    settings: Settings,
    target: String,
) -> Result<PresentedUpdate, String> {
    require_main(&window)?;
    if settings.provider.is_live() {
        return Err("Select a non-Live provider to continue this task.".into());
    }
    let run = {
        let state = app.state::<Session>();
        let mut saved = state.2.lock().unwrap();
        if saved
            .as_ref()
            .is_none_or(|run| run.request().window != target)
        {
            return Err("Select the original target to continue the interrupted task.".into());
        }
        saved.take().expect("validated checkpoint")
    };
    start_run(app, run, settings, None, None, None, true).await
}

async fn start_run(
    app: AppHandle,
    run: Run,
    settings: Settings,
    live_mic: Option<bool>,
    listen_first: Option<bool>,
    voice_capture: Option<u64>,
    resuming: bool,
) -> Result<PresentedUpdate, String> {
    let task = Arc::new(Task::default());
    *task.speech_start.lock().unwrap() =
        voice_capture.and_then(|id| app.state::<voice::Voice>().take_speech_start(id));
    task.takeover.store(
        matches!(
            run.request().mode,
            skydive_protocol::Mode::Drive | skydive_protocol::Mode::DryRun
        ),
        Ordering::Release,
    );
    let live = settings.provider.is_live();
    if !live {
        *task.checkpoint.lock().unwrap() = run.checkpoint();
    }
    let muted = live.then(|| {
        let (tx, rx) = watch::channel(!live_mic.unwrap_or(false));
        *task.live_mute.lock().unwrap() = Some(tx);
        rx
    });
    {
        let state = app.state::<Session>();
        let mut current = state.0.lock().unwrap();
        if resuming && current.is_some() {
            return Err("Another task is already active".into());
        }
        state.2.lock().unwrap().take();
        if let Some(previous) = current.replace(task.clone()) {
            previous.cancel();
        }
        dismiss(&app);
    }
    let share_image = settings.share_image && !matches!(settings.provider, Provider::Demo);
    let show_image = settings.show_image;
    let target = run.request().window.clone();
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
        .until_cancelled(BrainClient::spawn_live(
            settings,
            live && live_mic == Some(true) && listen_first == Some(true),
        ))
        .await
        .ok_or("Task was stopped")?
        .map_err(error)?;
    let planner = Arc::new(planner);
    let audio = muted
        .map(|muted| start_live_audio(&app, &task, &planner, muted))
        .transpose()?;
    if live && share_image {
        if let Some(image) = observation.jpeg.as_ref() {
            planner
                .offer_live_screen(image.clone())
                .await
                .map_err(error)?;
        }
        start_live_screen(&task, &planner, run.request().window.clone());
    }
    advance(
        &app,
        &task,
        Flow {
            run,
            planner,
            live,
            _audio: audio,
            share_image,
            show_image,
        },
        observation,
        Status::Preview,
    )
    .await
}

#[tauri::command]
fn live_mute(window: WebviewWindow, app: AppHandle, muted: bool) -> Result<(), String> {
    require_main(&window)?;
    if let Some(task) = app.state::<Session>().0.lock().unwrap().as_ref() {
        if let Some(toggle) = task.live_mute.lock().unwrap().as_ref() {
            toggle.send_replace(muted);
        }
    }
    Ok(())
}

fn start_live_audio(
    app: &AppHandle,
    task: &Arc<Task>,
    planner: &Arc<BrainClient>,
    muted: watch::Receiver<bool>,
) -> Result<LiveAudio, String> {
    let mut events = planner.live_events().map_err(error)?;
    planner.set_live_stop(task.stopped.clone()).map_err(error)?;
    let planner = planner.clone();
    let task = Arc::downgrade(task);
    let app = app.clone();
    Ok(LiveAudio(tauri::async_runtime::spawn(async move {
        let (pcm, output) = mpsc::channel(8);
        let report = app.clone();
        let level = app.clone();
        let audio = voice::live_audio(
            &planner,
            muted,
            output,
            move |message| {
                let _ = report.emit_to("main", "live-audio-error", message);
            },
            move |value| {
                let _ = level.emit_to("main", "live-level", value);
            },
        );
        tokio::pin!(audio);
        let mut audio_active = true;
        loop {
            tokio::select! {
                biased;
                event = events.recv() => match event {
                    Ok(LiveEvent::Audio(chunk)) => {
                        if pcm.try_send(chunk).is_ok() {
                            let _ = app.emit_to("main", "live-speaking", ());
                        }
                    }
                    Ok(LiveEvent::Notice(text)) => {
                        let state = app.state::<Session>();
                        let current = state.0.lock().unwrap();
                        if task.upgrade().is_some_and(|task| !task.stopped.load(Ordering::SeqCst)
                            && current.as_ref().is_some_and(|active| Arc::ptr_eq(active, &task))) {
                            let _ = app.emit_to("main", "live-notice", text);
                        }
                    }
                    Ok(LiveEvent::Transcript(text)) => {
                        let state = app.state::<Session>();
                        let current = state.0.lock().unwrap();
                        if task.upgrade().is_some_and(|task| !task.stopped.load(Ordering::SeqCst)
                            && current.as_ref().is_some_and(|active| Arc::ptr_eq(active, &task))) {
                            let _ = app.emit_to("main", "live-transcript", text);
                        }
                    }
                    Ok(LiveEvent::Interrupted) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if let Some(task) = task.upgrade() {
                            task.cancel();
                            let handle = app.clone();
                            let _ = app.run_on_main_thread(move || {
                                let current = handle.state::<Session>().0.lock().unwrap().as_ref().is_some_and(|current| Arc::ptr_eq(current, &task));
                                if current { stop_current(&handle); }
                            });
                        }
                        break;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
                result = &mut audio, if audio_active => {
                    if let Err(err) = result { let _ = app.emit_to("main", "live-audio-error", err.to_string()); }
                    audio_active = false;
                }
            }
        }
    })))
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
    if !flow.live {
        let mut checkpoint = task.checkpoint.lock().unwrap();
        if !task.stopped.load(Ordering::SeqCst) {
            *checkpoint = flow.run.checkpoint();
        }
    }
    let frame_ready =
        (flow.share_image && !flow.live && observation.jpeg.is_some()).then(Instant::now);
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
    if !task.stopped.load(Ordering::SeqCst) {
        if let Some(started) = frame_ready {
            report_latency(app, "frame_to_model", started, Instant::now());
        }
    }
    let mut pending = match next {
        Step::Proposal(pending) => pending,
        Step::Finished(status, note) => {
            task.checkpoint.lock().unwrap().take();
            task.takeover.store(false, Ordering::Release);
            return Ok(PresentedUpdate::new(Update {
                proposal: None,
                status,
                step,
                note,
            }));
        }
    };
    if !pending.proposal().mode.accepts_input()
        || matches!(pending.proposal().action, Action::Highlight { .. })
    {
        task.checkpoint.lock().unwrap().take();
    }
    if pending.proposal().mode.accepts_input() {
        match policy::for_action(app, &observation.window, &pending.proposal().action)
            .map_err(error)?
        {
            policy::Choice::AlwaysAsk => {
                flow.run.require_confirmation(&mut pending).map_err(error)?
            }
            policy::Choice::Deny => {
                return Err("This action is denied by your safety policy.".into());
            }
            policy::Choice::Default | policy::Choice::Auto => {}
        }
    }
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
    let overlay_ready = app.state::<OverlayReady>();
    let state = app.state::<Session>();
    let overlay = app
        .get_webview_window("overlay")
        .ok_or("Highlight window is unavailable")?;
    if !overlay_ready.ready.load(Ordering::Acquire) {
        let session = state.0.lock().unwrap();
        if task.stopped.load(Ordering::SeqCst)
            || session.as_ref().is_none_or(|s| !Arc::ptr_eq(s, task))
        {
            return Err("Task was stopped".into());
        }
        overlay.show().map_err(error)?;
    }
    task.until_cancelled(tokio::time::timeout(
        std::time::Duration::from_secs(2),
        overlay_ready.wait(),
    ))
    .await
    .ok_or("Task was stopped")?
    .map_err(|_| "Companion overlay is not ready")?;
    let session = state.0.lock().unwrap();
    if task.stopped.load(Ordering::SeqCst) || session.as_ref().is_none_or(|s| !Arc::ptr_eq(s, task))
    {
        return Err("Task was stopped".into());
    }
    overlay.set_ignore_cursor_events(true).map_err(error)?;
    let geometry = scene_geometry(app, &overlay, x, y, rect)?;
    let executable =
        proposal.mode.accepts_input() && !matches!(proposal.action, Action::Highlight { .. });
    let (arrived, arrival) = oneshot::channel();
    *task.companion.lock().unwrap() = executable.then(|| (proposal.id.clone(), arrived));
    show_scene(
        &overlay,
        geometry,
        &proposal.id,
        proposal.action.intent(),
        SceneMark::Flight,
    )?;
    let approval_deadline_ms = proposal.needs_approval.then(|| {
        let remaining = pending.remaining(Instant::now());
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .saturating_add(remaining)
            .as_millis() as u64
    });
    if executable {
        *task.pending.lock().unwrap() = Some(PendingStep {
            pending,
            observation,
            flow,
            arrival,
        });
    }
    let mut presented = PresentedUpdate::new(Update {
        proposal: Some(proposal),
        status,
        step,
        note: None,
    });
    presented.element_label = element_label;
    presented.thumbnail = thumbnail;
    presented.approval_deadline_ms = approval_deadline_ms;
    Ok(presented)
}

fn scene_geometry(
    app: &AppHandle,
    overlay: &WebviewWindow,
    x: i32,
    y: i32,
    rect: skydive_protocol::Rect,
) -> Result<FlightGeometry, String> {
    let monitor = overlay
        .monitor_from_point(f64::from(x), f64::from(y))
        .map_err(error)?;
    let panel = app
        .get_webview_window("main")
        .ok_or("Panel is unavailable")?;
    let panel_position = panel.outer_position().map_err(error)?;
    let panel_size = panel.outer_size().map_err(error)?;
    let scale = monitor.as_ref().map_or(1.0, tauri::Monitor::scale_factor);
    let work_right = monitor.as_ref().map(|monitor| {
        let area = monitor.work_area();
        f64::from(area.position.x) + f64::from(area.size.width)
    });
    Ok(flight_geometry(
        [x.into(), y.into(), rect.width.into(), rect.height.into()],
        [
            panel_position.x.into(),
            panel_position.y.into(),
            panel_size.width.into(),
            panel_size.height.into(),
        ],
        scale,
        work_right,
    ))
}

fn show_scene(
    overlay: &WebviewWindow,
    geometry: FlightGeometry,
    id: &str,
    intent: &str,
    mark: SceneMark,
) -> Result<(), String> {
    overlay.set_position(geometry.position).map_err(error)?;
    overlay.set_size(geometry.size).map_err(error)?;
    overlay.show().map_err(error)?;
    overlay
        .emit_to(
            "overlay",
            "highlight",
            SceneHighlight {
                id,
                intent,
                rect: geometry.rect,
                panel: geometry.panel,
                path: geometry.path,
                label_left: geometry.label_left,
                mark,
            },
        )
        .map_err(error)
}

#[derive(Clone, Serialize)]
struct SceneHighlight<'a> {
    id: &'a str,
    intent: &'a str,
    rect: [f64; 4],
    panel: [f64; 4],
    path: [[f64; 2]; 3],
    label_left: bool,
    mark: SceneMark,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum SceneMark {
    Flight,
    Replay,
    Circle,
    Arrow,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Annotation {
    Circle,
    Arrow,
}

#[tauri::command]
async fn replay_highlight(
    window: WebviewWindow,
    app: AppHandle,
    target: String,
    element: String,
) -> Result<(), String> {
    require_main(&window)?;
    show_local_mark(&app, target, element, SceneMark::Replay).await
}

#[tauri::command]
async fn annotate_control(
    window: WebviewWindow,
    app: AppHandle,
    target: String,
    element: String,
    annotation: Annotation,
) -> Result<(), String> {
    require_main(&window)?;
    let mark = match annotation {
        Annotation::Circle => SceneMark::Circle,
        Annotation::Arrow => SceneMark::Arrow,
    };
    show_local_mark(&app, target, element, mark).await
}

#[tauri::command]
fn clear_annotation(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    require_main(&window)?;
    app.emit_to("overlay", "clear-annotation", ())
        .map_err(error)
}

async fn show_local_mark(
    app: &AppHandle,
    target: String,
    element: String,
    mark: SceneMark,
) -> Result<(), String> {
    let (rect, (x, y)) = tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        let observation = Native.observe(&target, false)?;
        let rect = observation
            .elements
            .into_iter()
            .find(|node| node.id == element)
            .context("Control is no longer visible")?
            .rect;
        Ok((rect, Native.screen_position(&target, rect)?))
    })
    .await
    .map_err(error)?
    .map_err(error)?;
    let overlay = app
        .get_webview_window("overlay")
        .ok_or("Highlight window is unavailable")?;
    overlay.show().map_err(error)?;
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        app.state::<OverlayReady>().wait(),
    )
    .await
    .map_err(|_| "Companion overlay is not ready")?;
    let state = app.state::<Session>();
    let active = state.0.lock().unwrap();
    if active.as_ref().is_some_and(|task| {
        task.pending.lock().unwrap().is_some() || task.companion.lock().unwrap().is_some()
    }) {
        return Err("Finish the current action before marking a control".into());
    }
    overlay.set_ignore_cursor_events(true).map_err(error)?;
    let geometry = scene_geometry(app, &overlay, x, y, rect)?;
    show_scene(
        &overlay,
        geometry,
        &uuid::Uuid::new_v4().to_string(),
        "",
        mark,
    )
}

struct FlightGeometry {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    rect: [f64; 4],
    panel: [f64; 4],
    path: [[f64; 2]; 3],
    label_left: bool,
}

fn flight_geometry(
    [x, y, width, height]: [f64; 4],
    [px, py, pw, ph]: [f64; 4],
    scale: f64,
    work_right: Option<f64>,
) -> FlightGeometry {
    let end = [x + width / 2.0, y + height / 2.0];
    let start = [
        if end[0] <= px + pw / 2.0 { px } else { px + pw },
        py + (28.0 * scale).min(ph / 2.0),
    ];
    let mid = [
        (start[0] + end[0]) / 2.0,
        (start[1] + end[1]) / 2.0 - 32.0 * scale,
    ];
    let label = 194.0 * scale;
    let label_left = work_right.is_some_and(|right| end[0] + label > right);
    let left = x.min(start[0]).min(end[0]).floor() - label;
    let top = (y.min(start[1]).min(end[1]).min(mid[1]) - 12.0 * scale).floor();
    let right = (x + width).max(start[0]).max(end[0]).ceil() + label;
    let bottom = ((y + height).max(start[1]).max(end[1]) + 42.0 * scale).ceil();
    let position = PhysicalPosition::new(left as i32, top as i32);
    let size = PhysicalSize::new(
        (right - f64::from(position.x)).ceil() as u32,
        (bottom - top) as u32,
    );
    let fractions = |[x, y]: [f64; 2]| {
        [
            (x - f64::from(position.x)) / f64::from(size.width),
            (y - top) / f64::from(size.height),
        ]
    };
    let offset = fractions([x, y]);
    FlightGeometry {
        position,
        size,
        rect: [
            offset[0],
            offset[1],
            width / f64::from(size.width),
            height / f64::from(size.height),
        ],
        panel: panel_mask(position, size, [px, py, pw, ph]),
        path: [fractions(start), fractions(mid), fractions(end)],
        label_left,
    }
}

fn panel_mask(
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    [x, y, width, height]: [f64; 4],
) -> [f64; 4] {
    let horizontal =
        |x: f64| ((x - f64::from(position.x)) / f64::from(size.width.max(1))).clamp(0.0, 1.0);
    let vertical =
        |y: f64| ((y - f64::from(position.y)) / f64::from(size.height.max(1))).clamp(0.0, 1.0);
    [
        horizontal(x),
        vertical(y),
        horizontal(x + width),
        vertical(y + height),
    ]
}

#[tauri::command]
fn companion_ready(window: WebviewWindow, state: tauri::State<'_, OverlayReady>) {
    if window.label() == "overlay" {
        state.ready.store(true, Ordering::Release);
        state.changed.notify_waiters();
    }
}

#[tauri::command]
fn companion_arrived(window: WebviewWindow, app: AppHandle, id: String) {
    if window.label() != "overlay" {
        return;
    }
    if let Some(task) = app.state::<Session>().0.lock().unwrap().as_ref() {
        let mut companion = task.companion.lock().unwrap();
        if companion
            .as_ref()
            .is_some_and(|(current, _)| current == &id)
        {
            if let Some((_, arrived)) = companion.take() {
                let _ = arrived.send(());
            }
        }
    }
}

fn take_pending(task: &Task, id: &str) -> Result<PendingStep, String> {
    let mut pending = task.pending.lock().unwrap();
    match pending.as_ref() {
        Some(step) if step.pending.proposal().id == id => Ok(pending.take().unwrap()),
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
    let PendingStep {
        pending, mut flow, ..
    } = take_pending(&task, &id)?;
    flow.run.deny(pending).map_err(error)?;
    task.checkpoint.lock().unwrap().take();
    task.takeover.store(false, Ordering::Release);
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
    let PendingStep {
        pending,
        observation,
        mut flow,
        arrival,
    } = take_pending(&task, &id)?;
    let arrived = task
        .until_cancelled(tokio::time::timeout(
            std::time::Duration::from_secs(2),
            arrival,
        ))
        .await;
    if let Some(result) = arrived {
        result
            .map_err(|_| "Companion cursor did not reach the target")?
            .map_err(error)?;
    }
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
            let mut checkpoint = active.checkpoint.lock().unwrap();
            if active.stopped.load(Ordering::SeqCst) {
                return Ok((flow, Status::Stopped, None, None));
            }
            checkpoint.take();
            drop(checkpoint);
            let gate_started = Instant::now();
            let policy =
                policy::for_action(&app_handle, &observation.window, &pending.proposal().action)?;
            anyhow::ensure!(
                policy != policy::Choice::Deny,
                "This action is denied by your safety policy."
            );
            anyhow::ensure!(
                confirmed || policy != policy::Choice::AlwaysAsk,
                "Your safety policy now requires confirmation. Request a fresh proposal."
            );
            let approval = if confirmed {
                pending.approve(&id, gate_started)?
            } else {
                pending.authorize_automatic(&id, gate_started)?
            };
            trace_latency("local_gate", gate_started);
            let execution_started = Instant::now();
            let mut fresh = Native.apply(&approval, &observation, &active.stopped)?;
            if let Some(started) = active.speech_start.lock().unwrap().take() {
                report_latency(&app_handle, "speech_to_action", started, execution_started);
            }
            trace_latency("native_execute_and_observe", execution_started);
            let status = flow.run.record(approval, &fresh)?;
            if !flow.live {
                let mut checkpoint = active.checkpoint.lock().unwrap();
                if !active.stopped.load(Ordering::SeqCst) {
                    *checkpoint = flow.run.checkpoint();
                }
            }
            let mut warning = None;
            if !active.stopped.load(Ordering::SeqCst)
                && (flow.show_image || flow.share_image)
                && matches!(status, Status::Applied | Status::Verified)
            {
                match observe_for_panel(&fresh.window, flow.show_image, flow.share_image) {
                    Ok(with_image) => {
                        if with_image.jpeg.is_some() {
                            report_latency(
                                &app_handle,
                                "action_to_frame",
                                execution_started,
                                Instant::now(),
                            );
                        }
                        fresh = with_image;
                    }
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
    if presented.update.proposal.is_none() {
        task.takeover.store(false, Ordering::Release);
    }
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

#[tauri::command]
async fn inspect_target(window: WebviewWindow, target: String) -> Result<Inspection, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        Native.observe(&target, false).map(Inspection::from)
    })
    .await
    .map_err(error)?
    .map_err(error)
}

#[tauri::command]
async fn check_microphone(window: WebviewWindow) -> Result<bool, String> {
    require_main(&window)?;
    let (report, result) = oneshot::channel();
    std::thread::Builder::new()
        .name("microphone-readiness".into())
        .spawn(move || {
            let _ = report.send(voice::microphone_available());
        })
        .map_err(error)?;
    result.await.map_err(error)
}

#[tauri::command]
fn open_microphone_privacy(window: WebviewWindow) -> Result<(), String> {
    require_main(&window)?;
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg("ms-settings:privacy-microphone")
            .spawn()
            .map_err(error)?;
        Ok(())
    }
    #[cfg(not(windows))]
    Err("Open microphone permissions in your system settings.".into())
}

#[cfg(windows)]
fn watch_shortcuts(app: AppHandle) {
    use std::time::Duration;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT, VK_SPACE,
    };
    std::thread::spawn(move || {
        let mut held = false;
        let mut talking = false;
        let mut summon_held = false;
        let mut stop_held = false;
        let mut first: Option<Instant> = None;
        loop {
            let key_down = |key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe {
                GetAsyncKeyState(i32::from(key.0)) < 0
            };
            let ctrl = key_down(VK_CONTROL) && !key_down(VK_MENU);
            let shift = key_down(VK_SHIFT);
            let space = key_down(VK_SPACE);
            let push = ctrl && space && !shift;
            let summon = ctrl && shift && space;
            let stop = ctrl && shift && key_down(VK_BACK);
            if summon && !summon_held {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Some(panel) = handle.get_webview_window("main") {
                        if panel.is_visible().unwrap_or(false) {
                            let _ = panel.hide();
                        } else {
                            let _ = panel.show();
                            let _ = panel.set_focus();
                        }
                    }
                });
            }
            if stop && !stop_held {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || stop_current(&handle));
            }
            summon_held = summon;
            stop_held = stop;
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
        .manage(OverlayReady::default())
        .manage(Perception::default())
        .manage(policy::Policy::default())
        .manage(voice::Voice::default())
        .manage(voice::Speaker::default())
        .manage(offline_voice::OfflineVoice::default())
        .manage(local_setup::Operation::default())
        .on_window_event(|window, event| {
            if window.label() != "main"
                || !matches!(
                    event,
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_)
                )
            {
                return;
            }
            if let Some(overlay) = window.get_webview_window("overlay") {
                if let (Ok(panel), Ok(panel_size), Ok(position), Ok(size)) = (
                    window.outer_position(),
                    window.outer_size(),
                    overlay.outer_position(),
                    overlay.outer_size(),
                ) {
                    let mask = panel_mask(
                        position,
                        size,
                        [
                            panel.x.into(),
                            panel.y.into(),
                            panel_size.width.into(),
                            panel_size.height.into(),
                        ],
                    );
                    let _ = overlay.emit_to("overlay", "outline-mask", mask);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_windows,
            save_key,
            provider_has_key,
            provider_models,
            local_setup::local_status,
            local_setup::local_install,
            local_setup::local_start,
            local_setup::local_pull,
            local_setup::local_cancel,
            local_setup::open_ollama_download,
            check_brain,
            open_provider_key_page,
            stop,
            propose,
            continue_task,
            approve,
            execute_automatic,
            live_mute,
            companion_ready,
            companion_arrived,
            voice::voice_start,
            voice::voice_finish,
            offline_voice::offline_voice_status,
            offline_voice::offline_voice_download,
            offline_voice::offline_voice_cancel,
            voice::speak_reply,
            reject,
            reobserve,
            inspect_target,
            replay_highlight,
            annotate_control,
            clear_annotation,
            policy::application_policy,
            policy::set_application_policy,
            check_microphone,
            open_microphone_privacy,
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
            {
                watch_shortcuts(app.handle().clone());
                if let Some(panel) = app.get_webview_window("main") {
                    input_takeover::watch(app.handle().clone(), panel.hwnd()?.0 as isize);
                }
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Could not run openSkydive");
}

#[cfg(test)]
mod tests {
    #[test]
    fn companion_path_starts_at_panel_edge_and_ends_at_target_center() {
        let flight = flight_geometry(
            [-85.0, 110.0, 50.0, 20.0],
            [300.0, 94.0, 400.0, 640.0],
            1.25,
            Some(20.0),
        );
        let point = |[x, y]: [f64; 2]| {
            [
                f64::from(flight.position.x) + x * f64::from(flight.size.width),
                f64::from(flight.position.y) + y * f64::from(flight.size.height),
            ]
        };
        let [start, middle, end] = flight.path.map(point);
        assert!((start[0] - 300.0).abs() < 0.001 && (start[1] - 129.0).abs() < 0.001);
        assert!((end[0] + 60.0).abs() < 0.001 && (end[1] - 120.0).abs() < 0.001);
        assert!(middle[1] < start[1].min(end[1]));
        assert!(flight.label_left);
    }

    #[test]
    fn companion_outline_masks_the_panel_inside_the_overlay() {
        let flight = flight_geometry(
            [20.0, 30.0, 300.0, 350.0],
            [90.0, 70.0, 120.0, 200.0],
            1.25,
            None,
        );
        let [left, top, right, bottom] = flight.panel;
        let x = |v| f64::from(flight.position.x) + v * f64::from(flight.size.width);
        let y = |v| f64::from(flight.position.y) + v * f64::from(flight.size.height);
        assert!((x(left) - 90.0).abs() < 0.001);
        assert!((y(top) - 70.0).abs() < 0.001);
        assert!((x(right) - 210.0).abs() < 0.001);
        assert!((y(bottom) - 270.0).abs() < 0.001);
    }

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

    #[tokio::test]
    async fn cancellation_wins_when_an_in_flight_operation_also_finishes() {
        let task = Task::default();
        assert_eq!(
            task.until_cancelled(async {
                task.cancel();
                "ready"
            })
            .await,
            None
        );
        let next_task = Task::default();
        assert_eq!(
            next_task.until_cancelled(async { "ready" }).await,
            Some("ready")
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
