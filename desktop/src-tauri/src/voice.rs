use anyhow::{Context, Result, anyhow, bail, ensure};
use cpal::{
    FromSample, Sample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use openskydive_desktop::{Language, Provider, Settings, brain_link::BrainClient};
use skydive_protocol::media::AUDIO_RATE;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tokio::sync::{mpsc, oneshot, watch};

const CHUNK_SAMPLES: usize = AUDIO_RATE as usize / 50;
const CHUNK_BYTES: usize = CHUNK_SAMPLES * 2;
const MAX_CHUNKS: usize = 30 * 50;

pub(crate) async fn live_audio(
    client: &BrainClient,
    mut muted: watch::Receiver<bool>,
    output: mpsc::Receiver<Vec<u8>>,
    error: impl Fn(String) + Send + Sync + 'static,
    level: impl Fn(f32) + Send + Sync + 'static,
) -> Result<()> {
    struct SilenceOnDrop(Arc<AtomicBool>);
    impl Drop for SilenceOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let stopped = SilenceOnDrop(Arc::new(AtomicBool::new(false)));
    let playing = stopped.0.clone();
    let error = Arc::new(error);
    let (close, closed) = oneshot::channel::<()>();
    let (capture, mut input) = mpsc::channel(8);
    let (listen, signal) = watch::channel(Signal::Finish);
    let failed = Arc::new(AtomicBool::new(false));
    let stream_failed = failed.clone();
    let playback_error = error.clone();
    std::thread::Builder::new()
        .name("live-playback".into())
        .spawn(move || {
            if let Err(err) = play_live_output(output, playing) {
                playback_error(err.to_string());
            }
        })?;
    let capture_error = error.clone();
    let (recorded, recording) = oneshot::channel();
    std::thread::Builder::new()
        .name("live-recording".into())
        .spawn(move || {
            let mut signal = signal;
            if tauri::async_runtime::block_on(signal.wait_for(|s| *s == Signal::Listen)).is_err() {
                return;
            }
            match microphone(capture, stream_failed, signal) {
                Ok(stream) => {
                    let _ = closed.blocking_recv();
                    drop(stream);
                }
                Err(err) => capture_error(err.to_string()),
            }
            let _ = recorded.send(());
        })?;
    let result = async {
        let mut frames = 0u32;
        loop {
            let on = !*muted.borrow_and_update();
            listen.send_replace(if on { Signal::Listen } else { Signal::Finish });
            if !on {
                while input.try_recv().is_ok() {}
            }
            tokio::select! {
                biased;
                update = muted.changed() => { update.context("Live microphone control ended")?; }
                frame = input.recv() => {
                    let frame = frame.context("Live microphone ended")?;
                    ensure!(!failed.load(Ordering::Relaxed), "Live microphone overran or stopped");
                    if !*muted.borrow() {
                        if frames.is_multiple_of(5) { level(signal_level(&frame)); }
                        frames = frames.wrapping_add(1);
                        client.audio(&frame).await?;
                    }
                }
            }
        }
    }
    .await;
    drop(close);
    drop(listen);
    let _ = recording.await;
    result
}

const LIVE_AUDIO_SAMPLES: usize = AUDIO_RATE as usize / 2;

fn play_live_output(mut input: mpsc::Receiver<Vec<u8>>, stopped: Arc<AtomicBool>) -> Result<()> {
    let device = cpal::default_host()
        .default_output_device()
        .context("No audio output device")?;
    let supported = device.default_output_config()?;
    let config = supported.config();
    let queue = Arc::new(Mutex::new(VecDeque::with_capacity(LIVE_AUDIO_SAMPLES)));
    fn output<T: SizedSample + FromSample<f32>>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        queue: Arc<Mutex<VecDeque<i16>>>,
        stopped: Arc<AtomicBool>,
    ) -> Result<cpal::Stream> {
        let rate = u64::from(config.sample_rate.0);
        let channels = usize::from(config.channels);
        let mut phase = rate;
        let mut sample = 0.0;
        Ok(device.build_output_stream(
            config,
            move |buffer: &mut [T], _| {
                if stopped.load(Ordering::SeqCst) {
                    buffer.fill(T::from_sample_(0.0));
                    return;
                }
                let mut queue = queue.lock().unwrap();
                for frame in buffer.chunks_mut(channels) {
                    while phase >= rate {
                        sample = f32::from(queue.pop_front().unwrap_or(0)) / 32768.0;
                        phase -= rate;
                    }
                    frame.fill(T::from_sample_(sample));
                    phase += u64::from(AUDIO_RATE);
                }
            },
            |_| {},
            None,
        )?)
    }
    let stream = match supported.sample_format() {
        SampleFormat::F32 => output::<f32>(&device, &config, queue.clone(), stopped),
        SampleFormat::I16 => output::<i16>(&device, &config, queue.clone(), stopped),
        SampleFormat::U16 => output::<u16>(&device, &config, queue.clone(), stopped),
        _ => bail!("Unsupported audio output format"),
    }?;
    stream.play()?;
    while let Some(bytes) = input.blocking_recv() {
        let mut queue = queue.lock().unwrap();
        let samples = bytes
            .chunks_exact(2)
            .map(|sample| i16::from_le_bytes([sample[0], sample[1]]));
        let skip = (queue.len() + samples.len()).saturating_sub(LIVE_AUDIO_SAMPLES);
        let remove = skip.min(queue.len());
        queue.drain(..remove);
        queue.extend(samples.skip(skip - remove));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Signal {
    Listen,
    Finish,
    Cancel,
}

#[derive(Default)]
pub struct Voice(
    Mutex<Option<(u64, watch::Sender<Signal>)>>,
    Mutex<Option<(u64, std::time::Instant)>>,
);

#[derive(Default)]
pub struct Speaker {
    current: Mutex<Option<watch::Sender<bool>>>,
    playback: Arc<Mutex<()>>,
}

impl Speaker {
    pub fn stop(&self) {
        if let Some(previous) = self.current.lock().unwrap().take() {
            let _ = previous.send(true);
        }
    }
}

#[tauri::command]
pub async fn speak_reply(
    window: WebviewWindow,
    app: AppHandle,
    settings: Settings,
    text: String,
    provider: bool,
) -> Result<(), String> {
    super::require_main(&window)?;
    if text.trim().is_empty() || text.chars().count() > 500 || text.contains('\0') {
        return Err("Invalid spoken reply".into());
    }
    let speaker = app.state::<Speaker>();
    let (tx, mut signal) = watch::channel(false);
    if let Some(previous) = speaker.current.lock().unwrap().replace(tx) {
        let _ = previous.send(true);
    }
    let playback = speaker.playback.clone();
    let mut stop = signal.clone();
    let language = settings.language;
    let requested = async {
        let pcm = if provider {
            Some(
                BrainClient::spawn(settings)
                    .await?
                    .speak(text.clone())
                    .await?,
            )
        } else {
            None
        };
        tauri::async_runtime::spawn_blocking(move || {
            let _guard = playback.lock().unwrap();
            if *stop.borrow_and_update() {
                return Ok(());
            }
            play_reply(&text, pcm.as_deref(), language, || *stop.borrow())
        })
        .await?
    };
    tokio::select! {
        _ = signal.wait_for(|cancelled| *cancelled) => Ok(()),
        result = requested => result.map_err(super::error),
    }
}

#[cfg(windows)]
fn play_reply(
    text: &str,
    pcm: Option<&[u8]>,
    language: Language,
    stopped: impl Fn() -> bool,
) -> Result<()> {
    use windows::{
        Win32::{
            Media::{
                Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT},
                Speech::{
                    ISpeechVoice, SVSFIsNotXML, SVSFPurgeBeforeSpeak, SVSFlagsAsync, SpVoice,
                    SpeechVoiceSpeakFlags,
                },
            },
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
        },
        core::{BSTR, PCWSTR},
    };
    if let Some(pcm) = pcm {
        let wav = openskydive_desktop::speech::wav(pcm);
        ensure!(
            unsafe {
                PlaySoundW(
                    PCWSTR(wav.as_ptr().cast()),
                    None,
                    SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
                )
            }
            .as_bool(),
            "Windows could not play the provider's spoken reply"
        );
        let start = std::time::Instant::now();
        let length = Duration::from_secs_f64(pcm.len() as f64 / f64::from(AUDIO_RATE * 2));
        while !stopped() && start.elapsed() < length {
            std::thread::sleep(Duration::from_millis(20));
        }
        unsafe {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_ASYNC);
        }
        return Ok(());
    }
    unsafe {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let voice: ISpeechVoice = CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER)?;
        ensure!(
            voice.GetAudioOutputs(&BSTR::new(), &BSTR::new())?.Count()? > 0,
            "System speech has no audio output. Connect or enable a playback device."
        );
        let language_ids: &[&str] = match language {
            Language::English => &["409", "809", "c09", "1009"],
            Language::Chinese => &["804", "1004"],
            Language::Japanese => &["411"],
            Language::Korean => &["412"],
        };
        for id in language_ids {
            let filter = BSTR::from(format!("Language={id}"));
            if let Ok(tokens) = voice.GetVoices(&filter, &BSTR::new()) {
                if let Ok(token) = tokens.Item(0) {
                    if voice.putref_Voice(&token).is_ok() {
                        break;
                    }
                }
            }
        }
        voice.Speak(
            &BSTR::from(text),
            SpeechVoiceSpeakFlags(SVSFlagsAsync.0 | SVSFIsNotXML.0),
        )?;
        while !stopped() {
            if voice.WaitUntilDone(30)?.0 != 0 {
                return Ok(());
            }
        }
        voice.Speak(&BSTR::new(), SVSFPurgeBeforeSpeak)?;
        Ok(())
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn play_reply(
    text: &str,
    pcm: Option<&[u8]>,
    language: Language,
    stopped: impl Fn() -> bool,
) -> Result<()> {
    ensure!(
        pcm.is_none(),
        "Provider speech playback is available on Windows"
    );
    #[cfg(target_os = "macos")]
    let mut child = {
        let voice = match language {
            Language::English => "Samantha",
            Language::Chinese => "Tingting",
            Language::Japanese => "Kyoko",
            Language::Korean => "Yuna",
        };
        let mut command = std::process::Command::new("/usr/bin/say");
        command.args(["-v", voice, "--", text]).spawn()?
    };
    #[cfg(target_os = "linux")]
    let mut child = std::process::Command::new("/usr/bin/espeak-ng")
        .args(["-v", language.code(), "--", text])
        .spawn()
        .context("Install eSpeak NG to use system spoken replies.")?;
    while !stopped() {
        if let Some(status) = child.try_wait()? {
            #[cfg(target_os = "macos")]
            if !status.success() {
                child = std::process::Command::new("/usr/bin/say")
                    .args(["--", text])
                    .spawn()?;
                while !stopped() {
                    if let Some(status) = child.try_wait()? {
                        ensure!(status.success(), "System speech could not play the reply.");
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(30));
                }
                break;
            }
            ensure!(status.success(), "System speech could not play the reply.");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn play_reply(_: &str, _: Option<&[u8]>, _: Language, _: impl Fn() -> bool) -> Result<()> {
    bail!("Spoken replies are available on Windows")
}

impl Voice {
    pub fn stop(&self) {
        if let Some((_, signal)) = self.0.lock().unwrap().take() {
            let _ = signal.send(Signal::Cancel);
        }
        self.1.lock().unwrap().take();
    }

    pub fn take_speech_start(&self, id: u64) -> Option<std::time::Instant> {
        let mut speech = self.1.lock().unwrap();
        if speech.as_ref().is_some_and(|(capture, _)| *capture == id) {
            speech.take().map(|(_, time)| time)
        } else {
            None
        }
    }

    fn detect(&self, id: u64, endpoint: &mut Endpoint, bytes: &[u8]) -> bool {
        let was_spoken = endpoint.spoken;
        let ended = endpoint.push(bytes);
        if !was_spoken
            && endpoint.spoken
            && self
                .0
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|(capture, _)| *capture == id)
        {
            *self.1.lock().unwrap() = Some((id, std::time::Instant::now()));
        }
        ended
    }
}

#[derive(Clone, serde::Serialize)]
struct Update {
    id: u64,
    state: &'static str,
    text: String,
}

fn emit(app: &AppHandle, id: u64, state: &'static str, text: String) {
    let _ = app.emit_to("main", "voice-update", Update { id, state, text });
}

fn signal_level(pcm: &[u8]) -> f32 {
    pcm.chunks_exact(2)
        .map(|bytes| f32::from(i16::from_le_bytes([bytes[0], bytes[1]])).abs() / 32768.0)
        .fold(0.0, f32::max)
}

fn emit_level(app: &AppHandle, id: u64, pcm: &[u8]) {
    let _ = app.emit_to(
        "main",
        "voice-level",
        serde_json::json!({ "id": id, "level": signal_level(pcm) }),
    );
}

#[tauri::command]
pub fn voice_start(
    window: WebviewWindow,
    app: AppHandle,
    id: u64,
    settings: Settings,
    offline: Option<bool>,
) -> Result<(), String> {
    super::require_main(&window)?;
    let offline = offline.unwrap_or(false) || settings.provider == Provider::Ollama;
    if !offline {
        app.state::<Speaker>().stop();
    }
    let (tx, mut signal) = watch::channel(Signal::Listen);
    let state = app.state::<Voice>();
    let mut current = state.0.lock().unwrap();
    if let Some((_, previous)) = current.replace((id, tx)) {
        let _ = previous.send(Signal::Cancel);
    }
    state.1.lock().unwrap().take();
    drop(current);
    tauri::async_runtime::spawn(async move {
        let mut input_signal = signal.clone();
        let cancel = async {
            let _ = signal.wait_for(|value| *value == Signal::Cancel).await;
        };
        let result = tokio::select! {
            biased;
            _ = cancel => return,
            result = async {
                if offline {
                    capture_offline(&app, id, settings, &mut input_signal).await
                } else {
                    capture_and_transcribe(&app, id, settings, &mut input_signal).await
                }
            } => result,
        };
        let state = app.state::<Voice>();
        let mut current = state.0.lock().unwrap();
        if current.as_ref().is_some_and(|(active, _)| *active == id) {
            current.take();
            match result {
                Ok(text) => emit(&app, id, "final", text),
                Err(err) => emit(&app, id, "error", err.to_string()),
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub fn voice_finish(window: WebviewWindow, app: AppHandle, id: u64) -> Result<(), String> {
    super::require_main(&window)?;
    let state = app.state::<Voice>();
    if let Some((_, signal)) = state
        .0
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(active, _)| *active == id)
    {
        let _ = signal.send(Signal::Finish);
    }
    Ok(())
}

#[derive(Default)]
struct Endpoint {
    spoken: bool,
    quiet_chunks: usize,
}

#[derive(Default)]
struct PartialRequest {
    previous: String,
    submitted: bool,
}

impl PartialRequest {
    async fn update(
        &mut self,
        app: &AppHandle,
        id: u64,
        client: &BrainClient,
        signal: &watch::Receiver<Signal>,
    ) {
        if self.submitted {
            return;
        }
        let Ok(text) = client.transcript(false).await else {
            return;
        };
        if *signal.borrow() != Signal::Listen || text.is_empty() {
            return;
        }
        emit(app, id, "partial", text.clone());
        let stable = self.previous == text;
        self.previous = text.clone();
        if stable
            && text.split_whitespace().count() >= 3
            && client
                .voice_request_decision(text.clone())
                .await
                .is_ok_and(|decision| decision.for_me && decision.request_complete)
            && *signal.borrow() == Signal::Listen
        {
            self.submitted = true;
            emit(app, id, "intent", text);
        }
    }
}

impl Endpoint {
    fn push(&mut self, bytes: &[u8]) -> bool {
        let energy = bytes
            .chunks_exact(2)
            .map(|p| {
                let level = f64::from(i16::from_le_bytes([p[0], p[1]]));
                level * level
            })
            .sum::<f64>()
            / CHUNK_SAMPLES as f64;
        if energy > 420.0_f64.powi(2) {
            self.spoken = true;
            self.quiet_chunks = 0;
        } else if self.spoken {
            self.quiet_chunks += 1;
        }
        self.quiet_chunks >= 40
    }
}

async fn open_microphone(
    signal: &watch::Receiver<Signal>,
) -> Result<(
    mpsc::Receiver<Vec<u8>>,
    oneshot::Sender<()>,
    Arc<AtomicBool>,
)> {
    let (chunks, input) = mpsc::channel(450);
    let (drop_stream, finished) = oneshot::channel::<()>();
    let (started, ready) = oneshot::channel();
    let overflow = Arc::new(AtomicBool::new(false));
    let failed = overflow.clone();
    let listening = signal.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let stream = microphone(chunks, failed, listening);
        match stream {
            Ok(stream) => {
                if started.send(Ok(())).is_ok() {
                    let _ = finished.blocking_recv();
                }
                drop(stream);
            }
            Err(error) => {
                let _ = started.send(Err(error));
            }
        }
    });
    ready.await??;
    Ok((input, drop_stream, overflow))
}

async fn capture_offline(
    app: &AppHandle,
    id: u64,
    settings: Settings,
    signal: &mut watch::Receiver<Signal>,
) -> Result<String> {
    #[cfg(debug_assertions)]
    let fixture = std::env::var_os("OPENSKYDIVE_TEST_WAV");
    #[cfg(not(debug_assertions))]
    let fixture: Option<std::ffi::OsString> = None;
    let (mut input, capture, overflow) = if let Some(path) = fixture {
        #[cfg(debug_assertions)]
        {
            let wav = read_fixture(std::path::Path::new(&path)).await?;
            fixture_pcm(&wav)?;
            let (send, input) = mpsc::channel(2);
            tokio::spawn(async move {
                let mut pace = tokio::time::interval(Duration::from_millis(20));
                pace.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                for frame in wav[44..].chunks(CHUNK_BYTES) {
                    pace.tick().await;
                    if send.send(frame.to_vec()).await.is_err() {
                        break;
                    }
                }
            });
            (input, None, Arc::new(AtomicBool::new(false)))
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = path;
            unreachable!()
        }
    } else {
        let (input, capture, overflow) = open_microphone(signal).await?;
        (input, Some(capture), overflow)
    };
    let recognize = |audio: Vec<u8>| {
        let app = app.clone();
        let language = settings.language;
        tokio::task::spawn_blocking(move || super::offline_voice::recognize(&app, &audio, language))
    };
    emit(app, id, "listening", String::new());
    let mut endpoint = Endpoint::default();
    let mut audio = Vec::new();
    let mut partial = None;
    let mut previous = String::new();
    let mut submitted = false;
    let mut next_partial = 60;
    let mut frames = 0;
    let limit = tokio::time::sleep(Duration::from_secs(30));
    tokio::pin!(limit);
    while frames < MAX_CHUNKS {
        tokio::select! {
            biased;
            _ = &mut limit => break,
            _ = async { let _ = signal.wait_for(|value| *value != Signal::Listen).await; } => break,
            text = async {
                match partial.as_mut() {
                    Some(job) => job.await,
                    None => std::future::pending().await,
                }
            }, if partial.is_some() => {
                partial = None;
                let text = normalize_offline_text(text??);
                if text.is_empty() { continue; }
                emit(app, id, "partial", text.clone());
                if !submitted && text == previous && endpoint.quiet_chunks >= 10
                    && early_offline_command(&text) && *signal.borrow() == Signal::Listen {
                    submitted = true;
                    emit(app, id, "intent", text.clone());
                }
                previous = text;
            }
            frame = input.recv() => {
                let Some(frame) = frame else { break; };
                let spoken = endpoint.spoken;
                let ended = app.state::<Voice>().detect(id, &mut endpoint, &frame);
                if endpoint.spoken && endpoint.quiet_chunks == 0 {
                    app.state::<Speaker>().stop();
                }
                if !spoken && endpoint.spoken {
                    next_partial = frames + 60;
                }
                if frames % 5 == 0 { emit_level(app, id, &frame); }
                frames += 1;
                audio.extend(frame);
                if ended { break; }
                if endpoint.spoken && !submitted && partial.is_none() && frames >= next_partial {
                    partial = Some(recognize(audio.clone()));
                    next_partial = frames + 45;
                }
            }
        }
    }
    drop(capture);
    ensure!(
        !overflow.load(Ordering::Relaxed),
        "Microphone stream overran or stopped"
    );
    if !endpoint.spoken {
        return Ok(String::new());
    }
    emit(app, id, "transcribing", String::new());
    if let Some(partial) = partial {
        let _ = partial.await;
    }
    Ok(normalize_offline_text(recognize(audio).await??))
}

fn early_offline_command(text: &str) -> bool {
    matches!(
        text.to_ascii_lowercase().as_str(),
        "show window"
            | "显示窗口"
            | "ウィンドウを表示"
            | "창 표시"
            | "show editor"
            | "显示编辑器"
            | "エディターを表示"
            | "편집기 표시"
    )
}

fn normalize_offline_text(text: String) -> String {
    let stripped = text.trim_end_matches(['.', '。', '！', '!']);
    if early_offline_command(stripped) {
        stripped.to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod offline_tests {
    use super::*;

    #[test]
    fn early_offline_intent_is_limited_to_complete_visual_commands() {
        for phrase in [
            "Show editor.",
            "显示窗口。",
            "ウィンドウを表示。",
            "창 표시!",
        ] {
            assert!(early_offline_command(&normalize_offline_text(
                phrase.to_owned()
            )));
        }
        assert!(!early_offline_command("show"));
        assert!(!early_offline_command("type a line"));
    }
}

async fn capture_and_transcribe(
    app: &AppHandle,
    id: u64,
    settings: Settings,
    signal: &mut watch::Receiver<Signal>,
) -> Result<String> {
    let client = BrainClient::spawn(settings).await?;
    client.start_voice().await?;
    if *signal.borrow() != Signal::Listen {
        return Ok(String::new());
    }
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("OPENSKYDIVE_TEST_WAV") {
        return transcribe_fixture(app, id, &client, signal, std::path::Path::new(&path)).await;
    }
    let (mut input, drop_stream, overflow) = open_microphone(signal).await?;
    emit(app, id, "listening", String::new());
    let mut endpoint = Endpoint::default();
    let mut partial = PartialRequest::default();
    let mut sent = 0;
    let limit = tokio::time::sleep(Duration::from_secs(30));
    tokio::pin!(limit);
    loop {
        let payload = tokio::select! {
            biased;
            _ = &mut limit => break,
            _ = signal.wait_for(|value| *value != Signal::Listen) => break,
            frame = input.recv() => frame.context("Microphone capture ended")?,
        };
        ensure!(
            !overflow.load(Ordering::Relaxed),
            "Microphone stream overran or stopped"
        );
        let end = app.state::<Voice>().detect(id, &mut endpoint, &payload);
        if sent % 5 == 0 {
            emit_level(app, id, &payload);
        }
        client.audio(&payload).await?;
        sent += 1;
        if end || sent == MAX_CHUNKS {
            break;
        }
        if endpoint.spoken && sent % 65 == 0 {
            partial.update(app, id, &client, signal).await;
        }
    }
    drop(drop_stream);
    while sent < MAX_CHUNKS {
        let Ok(payload) = input.try_recv() else { break };
        let end = app.state::<Voice>().detect(id, &mut endpoint, &payload);
        client.audio(&payload).await?;
        sent += 1;
        if end {
            break;
        }
    }
    ensure!(
        !overflow.load(Ordering::Relaxed),
        "Microphone stream overran or stopped"
    );
    if !endpoint.spoken {
        return Ok(String::new());
    }
    emit(app, id, "transcribing", String::new());
    client.transcript(true).await
}

#[cfg(debug_assertions)]
async fn read_fixture(path: &std::path::Path) -> Result<Vec<u8>> {
    use std::io::Read;

    tokio::task::spawn_blocking({
        let path = path.to_owned();
        move || -> Result<Vec<u8>> {
            let mut wav = Vec::new();
            std::fs::File::open(path)?
                .take((44 + MAX_CHUNKS * CHUNK_BYTES + 1) as u64)
                .read_to_end(&mut wav)?;
            Ok(wav)
        }
    })
    .await?
}

#[cfg(debug_assertions)]
async fn transcribe_fixture(
    app: &AppHandle,
    id: u64,
    client: &BrainClient,
    signal: &mut watch::Receiver<Signal>,
    path: &std::path::Path,
) -> Result<String> {
    let wav = read_fixture(path).await?;
    let pcm = fixture_pcm(&wav)?;
    emit(app, id, "listening", String::new());
    let mut pace = tokio::time::interval(Duration::from_millis(20));
    pace.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut endpoint = Endpoint::default();
    let mut partial = PartialRequest::default();
    for (index, frame) in pcm.chunks(CHUNK_BYTES).enumerate() {
        if index % 5 == 0 {
            emit_level(app, id, frame);
        }
        tokio::select! {
            biased;
            _ = signal.wait_for(|value| *value != Signal::Listen) => break,
            _ = pace.tick() => {}
        }
        let end = app.state::<Voice>().detect(id, &mut endpoint, frame);
        client.audio(frame).await?;
        if end {
            break;
        }
        if endpoint.spoken && (index + 1) % 65 == 0 {
            partial.update(app, id, client, signal).await;
        }
    }
    if !endpoint.spoken {
        return Ok(String::new());
    }
    emit(app, id, "transcribing", String::new());
    client.transcript(true).await
}

#[cfg(debug_assertions)]
fn fixture_pcm(wav: &[u8]) -> Result<&[u8]> {
    let pcm = wav.get(44..).context("Incomplete test WAV")?;
    ensure!(
        !pcm.is_empty() && pcm.len() <= MAX_CHUNKS * CHUNK_BYTES && pcm.len() % 2 == 0,
        "Invalid test WAV length"
    );
    ensure!(
        wav[..44] == openskydive_desktop::speech::wav(pcm)[..44],
        "Test WAV must be canonical mono PCM16 at 24 kHz"
    );
    Ok(pcm)
}

pub(crate) fn microphone_available() -> bool {
    cpal::default_host()
        .default_input_device()
        .is_some_and(|device| device.default_input_config().is_ok())
}

fn microphone(
    output: mpsc::Sender<Vec<u8>>,
    failed: Arc<AtomicBool>,
    listening: watch::Receiver<Signal>,
) -> Result<cpal::Stream> {
    let device = cpal::default_host()
        .default_input_device()
        .context("No microphone is available")?;
    let supported = device
        .default_input_config()
        .context("Cannot read microphone format")?;
    let config = supported.config();
    fn stream<T: SizedSample + Sample>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        output: mpsc::Sender<Vec<u8>>,
        failed: Arc<AtomicBool>,
        listening: watch::Receiver<Signal>,
    ) -> Result<cpal::Stream>
    where
        f32: FromSample<T>,
    {
        let mut converter = Converter::new(config.sample_rate.0, usize::from(config.channels));
        let stream_error = failed.clone();
        Ok(device.build_input_stream(
            config,
            move |samples: &[T], _| {
                if *listening.borrow() != Signal::Listen {
                    return;
                }
                converter.push(samples, |chunk| {
                    if let Err(mpsc::error::TrySendError::Full(_)) = output.try_send(chunk) {
                        failed.store(true, Ordering::Relaxed);
                    }
                });
            },
            move |_| {
                stream_error.store(true, Ordering::Relaxed);
            },
            None,
        )?)
    }
    let stream = match supported.sample_format() {
        SampleFormat::F32 => stream::<f32>(&device, &config, output, failed, listening),
        SampleFormat::I16 => stream::<i16>(&device, &config, output, failed, listening),
        SampleFormat::U16 => stream::<u16>(&device, &config, output, failed, listening),
        _ => bail!("Unsupported microphone sample format"),
    }
    .map_err(|_| anyhow!("Cannot open microphone; check OS microphone permissions"))?;
    stream.play().context("Cannot start microphone")?;
    Ok(stream)
}

struct Converter {
    rate: u32,
    channels: usize,
    phase: u32,
    chunk: Vec<u8>,
}

impl Converter {
    fn new(rate: u32, channels: usize) -> Self {
        Self {
            rate,
            channels,
            phase: 0,
            chunk: Vec::with_capacity(CHUNK_BYTES),
        }
    }

    fn push<T: Sample>(&mut self, samples: &[T], mut emit: impl FnMut(Vec<u8>))
    where
        f32: FromSample<T>,
    {
        for frame in samples.chunks_exact(self.channels) {
            let mono =
                frame.iter().copied().map(f32::from_sample).sum::<f32>() / self.channels as f32;
            self.phase += AUDIO_RATE;
            while self.phase >= self.rate {
                self.phase -= self.rate;
                self.chunk
                    .extend_from_slice(&i16::from_sample(mono.clamp(-1.0, 1.0)).to_le_bytes());
                if self.chunk.len() == CHUNK_BYTES {
                    emit(std::mem::replace(
                        &mut self.chunk,
                        Vec::with_capacity(CHUNK_BYTES),
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(debug_assertions)]
    #[test]
    fn test_wav_requires_canonical_pcm() {
        let pcm = [1, 2, 3, 4];
        let mut wav = openskydive_desktop::speech::wav(&pcm);
        assert_eq!(fixture_pcm(&wav).unwrap(), pcm);
        wav[24] ^= 1;
        assert!(fixture_pcm(&wav).is_err());
        assert!(fixture_pcm(&wav[..42]).is_err());
    }
    use super::*;

    #[test]
    fn stereo_48khz_converts_to_20ms_pcm_chunks() {
        let mut converter = Converter::new(48_000, 2);
        let mut chunks = Vec::new();
        converter.push(&[0.5_f32; 960 * 2], |chunk| chunks.push(chunk));
        assert_eq!(chunks, vec![16_384_i16.to_le_bytes().repeat(CHUNK_SAMPLES)]);
    }

    #[test]
    fn endpoint_requires_speech_then_eight_hundred_ms_of_silence() {
        let mut endpoint = Endpoint::default();
        for _ in 0..50 {
            assert!(!endpoint.push(&[0; CHUNK_BYTES]));
        }
        assert!(!endpoint.push(&1000_i16.to_le_bytes().repeat(CHUNK_SAMPLES)));
        for _ in 0..39 {
            assert!(!endpoint.push(&[0; CHUNK_BYTES]));
        }
        assert!(endpoint.push(&[0; CHUNK_BYTES]));
    }
}
