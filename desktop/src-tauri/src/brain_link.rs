use crate::Settings;
use crate::live::{Live, LiveDisconnected};
use crate::speech::{MAX_CAPTURE_BYTES, MAX_VOICE_BYTES, RequestDecision, Speech};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use skydive_brain::{Candidate, Planner, Receipt};
use skydive_protocol::{
    Action, Decision, Observation, Request, Status, command,
    media::{Frame, Kind, MAX_AUDIO_BYTES},
};
use std::{
    io::{BufRead, Write},
    net::Ipv4Addr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    process::{Child, ChildStdin, Command},
    sync::{Mutex, broadcast, mpsc, oneshot, watch},
    time::timeout,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, accept_hdr_async_with_config, connect_async_with_config,
    tungstenite::{
        Message,
        handshake::server::{Request as Upgrade, Response as Upgraded},
        protocol::WebSocketConfig,
    },
};
use uuid::Uuid;

const VERSION: u32 = 1;
const PATH: &str = "/v1/session";
const STARTUP: Duration = Duration::from_secs(5);
const MAX_BOOTSTRAP_BYTES: u64 = 16 * 1024;
const MAX_CONTROL_BYTES: usize = 8 * 1024 * 1024;

fn wire_limits() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_frame_size(Some(MAX_CONTROL_BYTES))
        .max_message_size(Some(MAX_CONTROL_BYTES))
        .max_write_buffer_size(MAX_CONTROL_BYTES + 256 * 1024)
}

#[derive(Serialize, Deserialize)]
struct Bootstrap {
    settings: Settings,
    client_nonce: Uuid,
    brain_nonce: Uuid,
    listen_first: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ClientEvent {
    Hello {
        version: u32,
        nonce: Uuid,
    },
    Observe {
        request: Request,
        observation: Observation,
        #[serde(default)]
        screen_sequence: Option<u32>,
        receipts: Vec<WireReceipt>,
    },
    VoiceStart,
    VoiceTranscript {
        final_segment: bool,
    },
    VoiceRequestDecision {
        text: String,
    },
    Speak {
        text: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum BrainEvent {
    Hello {
        version: u32,
        nonce: Uuid,
    },
    Command {
        line: String,
        decision: Option<Decision>,
    },
    VoiceReady,
    Transcript {
        text: String,
    },
    VoiceRequestDecision {
        for_me: bool,
        request_complete: bool,
    },
    Spoken,
    Interrupted,
    LiveNotice {
        text: String,
    },
    LiveTranscript {
        text: String,
    },
    Error {
        message: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
struct WireReceipt {
    intent: String,
    status: Status,
}

pub struct BrainClient {
    wire: Option<Mutex<ClientWire>>,
    live: Option<LiveClient>,
    screen: watch::Sender<Option<String>>,
    restart: Option<(PathBuf, Settings)>,
}

#[derive(Clone)]
pub enum LiveEvent {
    Audio(Vec<u8>),
    Notice(String),
    Transcript(String),
    Interrupted,
}

struct LiveClient {
    commands: mpsc::Sender<LiveCommand>,
    events: broadcast::Sender<LiveEvent>,
    stop: watch::Sender<Option<Arc<AtomicBool>>>,
    driver: tokio::task::JoinHandle<()>,
}

impl Drop for LiveClient {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

enum LiveCommand {
    Observe(ClientEvent, oneshot::Sender<Result<BrainEvent>>),
    Audio(Vec<u8>),
}

enum LiveIo {
    Audio(Vec<u8>),
    Notice(String),
    Transcript(String),
    Candidate(Result<Candidate>),
    Frame(Result<Option<Message>>),
}

struct ClientWire {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    clock: Instant,
    last_screen: Option<(u32, String)>,
    audio_sequence: u32,
    _stdin: ChildStdin,
    _child: Child,
}

impl BrainClient {
    pub async fn spawn(settings: Settings) -> Result<Self> {
        Self::spawn_live(settings, false).await
    }

    pub async fn spawn_live(settings: Settings, listen_first: bool) -> Result<Self> {
        let exe = std::env::current_exe()?.with_file_name(if cfg!(windows) {
            "openskydive-brain.exe"
        } else {
            "openskydive-brain"
        });
        Self::spawn_config(&exe, settings, listen_first).await
    }

    pub async fn spawn_from(exe: &Path, settings: Settings) -> Result<Self> {
        Self::spawn_config(exe, settings, false).await
    }

    async fn spawn_config(exe: &Path, settings: Settings, listen_first: bool) -> Result<Self> {
        let client_wire = ClientWire::connect(exe, settings.clone(), listen_first).await?;
        let (screen, camera) = watch::channel(None);
        let mut restart = None;
        let (wire, live) = if settings.provider.is_live() {
            let (commands, input) = mpsc::channel(16);
            let (events, _) = broadcast::channel(16);
            let (stop, stopped) = watch::channel(None);
            let driver = tokio::spawn(drive_live(
                client_wire,
                camera,
                input,
                events.clone(),
                stopped,
            ));
            (
                None,
                Some(LiveClient {
                    commands,
                    events,
                    stop,
                    driver,
                }),
            )
        } else {
            restart = Some((exe.to_path_buf(), settings));
            (Some(Mutex::new(client_wire)), None)
        };
        Ok(Self {
            wire,
            live,
            screen,
            restart,
        })
    }
}

impl ClientWire {
    async fn connect(exe: &Path, settings: Settings, listen_first: bool) -> Result<Self> {
        timeout(STARTUP, Self::start(exe, settings, listen_first))
            .await
            .context("The planning process did not start in time")?
    }

    async fn start(exe: &Path, settings: Settings, listen_first: bool) -> Result<Self> {
        let mut command = Command::new(exe);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        let mut child = command
            .spawn()
            .context("Cannot start the openskydive-brain companion executable")?;
        let mut stdin = child.stdin.take().context("Brain stdin is unavailable")?;
        let mut stdout =
            BufReader::new(child.stdout.take().context("Brain stdout is unavailable")?);
        let bootstrap = Bootstrap {
            settings,
            client_nonce: Uuid::new_v4(),
            brain_nonce: Uuid::new_v4(),
            listen_first,
        };
        let config = serde_json::to_vec(&bootstrap)?;
        ensure!(
            config.len() < MAX_BOOTSTRAP_BYTES as usize,
            "Brain configuration is too large"
        );
        stdin.write_all(&config).await?;
        stdin.write_all(b"\n").await?;
        let mut ready = String::new();
        (&mut stdout).take(8).read_line(&mut ready).await?;
        ensure!(ready.ends_with('\n'), "Brain did not send a complete port");
        let port: u16 = ready
            .trim()
            .parse()
            .context("Brain failed to initialize its loopback session")?;
        let (mut wire, _) = connect_async_with_config(
            format!("ws://127.0.0.1:{port}{PATH}"),
            Some(wire_limits()),
            true,
        )
        .await?;
        send(
            &mut wire,
            &ClientEvent::Hello {
                version: VERSION,
                nonce: bootstrap.client_nonce,
            },
        )
        .await?;
        let BrainEvent::Hello { version, nonce } = receive(&mut wire).await? else {
            bail!("Unexpected brain handshake");
        };
        ensure!(
            version == VERSION && nonce == bootstrap.brain_nonce,
            "Brain handshake mismatch"
        );
        Ok(Self {
            socket: wire,
            clock: Instant::now(),
            last_screen: None,
            audio_sequence: 0,
            _stdin: stdin,
            _child: child,
        })
    }
}

impl BrainClient {
    pub async fn offer_live_screen(&self, jpeg: String) -> Result<()> {
        ensure!(self.live.is_some(), "No Live session");
        self.screen.send(Some(jpeg)).context("Live session ended")?;
        Ok(())
    }

    pub fn live_events(&self) -> Result<broadcast::Receiver<LiveEvent>> {
        Ok(self
            .live
            .as_ref()
            .context("No Live session")?
            .events
            .subscribe())
    }

    pub fn set_live_stop(&self, flag: Arc<AtomicBool>) -> Result<()> {
        self.live
            .as_ref()
            .context("No Live session")?
            .stop
            .send(Some(flag))
            .context("Live session ended")
    }

    pub async fn start_voice(&self) -> Result<()> {
        let mut wire = self.standard()?.lock().await;
        send(&mut wire.socket, &ClientEvent::VoiceStart).await?;
        match receive(&mut wire.socket).await? {
            BrainEvent::VoiceReady => {
                wire.audio_sequence = 0;
                Ok(())
            }
            BrainEvent::Error { message } => bail!("{message}"),
            _ => bail!("Unexpected response to voice start"),
        }
    }

    pub async fn audio(&self, payload: &[u8]) -> Result<()> {
        if let Some(live) = &self.live {
            live.commands
                .send(LiveCommand::Audio(payload.to_vec()))
                .await
                .context("Live session ended")
        } else {
            self.standard()?.lock().await.send_audio(payload).await
        }
    }

    fn standard(&self) -> Result<&Mutex<ClientWire>> {
        self.wire
            .as_ref()
            .context("This command requires a standard session")
    }

    pub async fn transcript(&self, final_segment: bool) -> Result<String> {
        let mut wire = self.standard()?.lock().await;
        send(
            &mut wire.socket,
            &ClientEvent::VoiceTranscript { final_segment },
        )
        .await?;
        match receive(&mut wire.socket).await? {
            BrainEvent::Transcript { text } => Ok(text),
            BrainEvent::Error { message } => bail!("{message}"),
            _ => bail!("Unexpected transcription response"),
        }
    }

    pub async fn voice_request_decision(&self, text: String) -> Result<RequestDecision> {
        let mut wire = self.standard()?.lock().await;
        send(
            &mut wire.socket,
            &ClientEvent::VoiceRequestDecision { text },
        )
        .await?;
        match receive(&mut wire.socket).await? {
            BrainEvent::VoiceRequestDecision {
                for_me,
                request_complete,
            } => Ok(RequestDecision {
                for_me,
                request_complete,
            }),
            BrainEvent::Error { message } => bail!("{message}"),
            _ => bail!("Unexpected partial request decision"),
        }
    }

    pub async fn speak(&self, text: String) -> Result<Vec<u8>> {
        let mut wire = self.standard()?.lock().await;
        send(&mut wire.socket, &ClientEvent::Speak { text }).await?;
        let mut pcm = Vec::new();
        let mut previous = None;
        loop {
            match receive_message(&mut wire.socket).await? {
                Some(Message::Binary(bytes)) => {
                    let frame = Frame::decode(&bytes)?;
                    ensure!(
                        frame.kind == Kind::VoiceOut
                            && pcm.len() + frame.payload.len() <= MAX_VOICE_BYTES,
                        "Invalid spoken reply frame"
                    );
                    previous = Some(media_order(frame, previous)?);
                    pcm.extend_from_slice(frame.payload);
                }
                Some(Message::Text(text)) => match serde_json::from_str(text.as_str())? {
                    BrainEvent::Spoken if !pcm.is_empty() => return Ok(pcm),
                    BrainEvent::Error { message } => bail!("{message}"),
                    _ => bail!("Unexpected speech response"),
                },
                _ => bail!("Speech connection closed"),
            }
        }
    }
}

#[async_trait]
impl Planner for BrainClient {
    async fn plan(&self, request: &Request, observation: &Observation) -> Result<Action> {
        self.next(request, observation, &[]).await
    }

    async fn next(
        &self,
        request: &Request,
        observation: &Observation,
        history: &[Receipt],
    ) -> Result<Action> {
        Ok(self.candidate(request, observation, history).await?.action)
    }

    async fn candidate(
        &self,
        request: &Request,
        observation: &Observation,
        history: &[Receipt],
    ) -> Result<Candidate> {
        let event = ClientEvent::Observe {
            request: request.clone(),
            observation: observation.clone(),
            screen_sequence: None,
            receipts: history
                .iter()
                .map(|r| WireReceipt {
                    intent: r.intent.clone(),
                    status: r.status,
                })
                .collect(),
        };
        let reply = if let Some(live) = &self.live {
            let (response, rx) = oneshot::channel();
            live.commands
                .send(LiveCommand::Observe(event, response))
                .await
                .context("Live session ended")?;
            rx.await.context("Live session ended")??
        } else {
            let mut wire = self.standard()?.lock().await;
            let first = wire.plan_exchange(event.clone()).await;
            if first.as_ref().is_err_and(connection_lost) {
                let (exe, settings) = self.restart.as_ref().context("Brain cannot restart")?;
                *wire = ClientWire::connect(exe, settings.clone(), false).await?;
                wire.plan_exchange(event).await?
            } else {
                first?
            }
        };
        match reply {
            BrainEvent::Command { line, decision } => Ok(Candidate {
                action: command::decode(&line).context("Invalid brain command")?,
                decision,
            }),
            BrainEvent::Error { message } => bail!("{message}"),
            _ => bail!("Unexpected planning response"),
        }
    }
}

async fn drive_live(
    mut wire: ClientWire,
    mut camera: watch::Receiver<Option<String>>,
    mut input: mpsc::Receiver<LiveCommand>,
    events: broadcast::Sender<LiveEvent>,
    stopped: watch::Receiver<Option<Arc<AtomicBool>>>,
) {
    let mut response: Option<oneshot::Sender<Result<BrainEvent>>> = None;
    let mut startup_error = None;
    let mut previous_voice = None;
    let result = async {
        loop {
            tokio::select! {
                incoming = receive_message(&mut wire.socket) => match incoming?.context("Live session closed")? {
                    Message::Binary(data) => {
                        let frame = Frame::decode(&data)?;
                        ensure!(frame.kind == Kind::VoiceOut, "Unexpected Live media");
                        previous_voice = Some(media_order(frame, previous_voice)?);
                        let _ = events.send(LiveEvent::Audio(frame.payload.to_vec()));
                    }
                    Message::Text(data) => match serde_json::from_str::<BrainEvent>(data.as_str())? {
                        BrainEvent::Interrupted => {
                            if let Some(flag) = stopped.borrow().as_ref() { flag.store(true, Ordering::SeqCst); }
                            let _ = events.send(LiveEvent::Interrupted);
                            bail!("Live interrupted by speech");
                        }
                        BrainEvent::LiveNotice { text } => {
                            let _ = events.send(LiveEvent::Notice(text));
                        }
                        BrainEvent::LiveTranscript { text } => {
                            let _ = events.send(LiveEvent::Transcript(text));
                        }
                        event => if let Some(response) = response.take() {
                            let _ = response.send(Ok(event));
                        } else if let BrainEvent::Error { message } = event {
                            startup_error = Some(message);
                        } else {
                            bail!("Unsolicited Live command");
                        },
                    },
                    _ => bail!("Unexpected Live message"),
                },
                _ = camera.changed() => {
                    let jpeg = camera.borrow_and_update().clone();
                    if let Some(jpeg) = jpeg { wire.send_screen(jpeg).await?; }
                }
                command = input.recv() => match command.context("Live client closed")? {
                    LiveCommand::Observe(mut event, tx) => {
                        ensure!(response.is_none(), "Concurrent Live requests");
                        response = Some(tx);
                        if let Some(message) = startup_error.take() { bail!("{message}"); }
                        let jpeg = camera.borrow_and_update().clone();
                        if let Some(jpeg) = jpeg { wire.send_screen(jpeg).await?; }
                        wire.observe(&mut event).await?;
                    }
                    LiveCommand::Audio(bytes) => wire.send_audio(&bytes).await?,
                },
            }
        }
        #[allow(unreachable_code)]
        Ok::<_, anyhow::Error>(())
    }.await;
    if let Some(response) = response {
        let _ = response.send(result.map(|_| unreachable!()));
    }
}

impl ClientWire {
    async fn plan_exchange(&mut self, mut event: ClientEvent) -> Result<BrainEvent> {
        self.observe(&mut event).await?;
        receive(&mut self.socket).await
    }

    async fn observe(&mut self, event: &mut ClientEvent) -> Result<()> {
        let ClientEvent::Observe {
            observation,
            screen_sequence,
            ..
        } = event
        else {
            unreachable!()
        };
        if let Some(jpeg) = observation.jpeg.take() {
            *screen_sequence = Some(self.send_screen(jpeg).await?);
        }
        send(&mut self.socket, event).await
    }

    async fn send_audio(&mut self, payload: &[u8]) -> Result<()> {
        let sequence = self
            .audio_sequence
            .checked_add(1)
            .context("Audio sequence overflow")?;
        let bytes = Frame {
            kind: Kind::AudioIn,
            timestamp: self.clock.elapsed().as_secs_f64(),
            sequence,
            payload,
        }
        .encode()?;
        self.socket.send(Message::Binary(bytes.into())).await?;
        self.audio_sequence = sequence;
        Ok(())
    }
    async fn send_screen(&mut self, jpeg: String) -> Result<u32> {
        let sequence = match &self.last_screen {
            Some((sequence, previous)) if previous == &jpeg => return Ok(*sequence),
            Some((sequence, _)) => sequence
                .checked_add(1)
                .context("Screen sequence overflow")?,
            None => 1,
        };
        let payload = STANDARD
            .decode(&jpeg)
            .context("Invalid observation JPEG encoding")?;
        let bytes = Frame {
            kind: Kind::ScreenJpeg,
            timestamp: self.clock.elapsed().as_secs_f64(),
            sequence,
            payload: &payload,
        }
        .encode()?;
        self.socket.send(Message::Binary(bytes.into())).await?;
        self.last_screen = Some((sequence, jpeg));
        Ok(sequence)
    }
}

pub fn serve(runtime: tokio::runtime::Runtime, reusable: bool) -> Result<()> {
    let mut stdin = std::io::stdin().lock();
    let mut config = String::new();
    std::io::Read::take(&mut stdin, MAX_BOOTSTRAP_BYTES).read_line(&mut config)?;
    ensure!(
        config.ends_with('\n'),
        "Brain configuration is incomplete or too large"
    );
    let bootstrap: Bootstrap = serde_json::from_str(&config)?;
    if reusable {
        ensure!(
            !bootstrap.client_nonce.is_nil()
                && !bootstrap.brain_nonce.is_nil()
                && bootstrap.client_nonce != bootstrap.brain_nonce,
            "Serve mode requires separate client and brain nonces"
        );
    } else {
        std::thread::spawn(|| {
            let _ = std::io::Read::read(&mut std::io::stdin().lock(), &mut [0u8]);
            std::process::exit(0);
        });
    }
    drop(stdin);
    runtime.block_on(async {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let planner = (!bootstrap.settings.provider.is_live())
            .then(|| bootstrap.settings.planner())
            .transpose()?;
        println!("{}", listener.local_addr()?.port());
        std::io::stdout().flush()?;
        if reusable {
            loop {
                let wire = accept_client(&listener, &bootstrap).await?;
                let _ = serve_session(wire, &bootstrap, planner.as_deref()).await;
            }
        }
        let wire = timeout(STARTUP, accept_client(&listener, &bootstrap)).await??;
        drop(listener);
        serve_session(wire, &bootstrap, planner.as_deref()).await
    })
}

async fn accept_client(
    listener: &TcpListener,
    bootstrap: &Bootstrap,
) -> Result<WebSocketStream<TcpStream>> {
    loop {
        let (stream, _) = listener.accept().await?;
        let session = timeout(Duration::from_secs(1), async {
            let mut wire = accept_hdr_async_with_config(
                stream,
                |request: &Upgrade, response: Upgraded| {
                    if request.uri().path() != PATH || request.headers().contains_key("origin") {
                        return Err(Upgraded::builder()
                            .status(403)
                            .body(None)
                            .expect("valid response"));
                    }
                    Ok(response)
                },
                Some(wire_limits()),
            )
            .await?;
            match receive(&mut wire).await? {
                ClientEvent::Hello { version, nonce }
                    if version == VERSION && nonce == bootstrap.client_nonce =>
                {
                    send(
                        &mut wire,
                        &BrainEvent::Hello {
                            version: VERSION,
                            nonce: bootstrap.brain_nonce,
                        },
                    )
                    .await?;
                    Ok::<_, anyhow::Error>(wire)
                }
                _ => bail!("Client handshake mismatch"),
            }
        })
        .await;
        if let Ok(Ok(wire)) = session {
            break Ok::<_, anyhow::Error>(wire);
        }
    }
}

async fn serve_session(
    mut wire: WebSocketStream<TcpStream>,
    bootstrap: &Bootstrap,
    planner: Option<&dyn Planner>,
) -> Result<()> {
    let (outgoing, mut media) = mpsc::channel(16);
    let (notices, mut notice) = mpsc::channel(4);
    let (transcripts, mut transcript) = watch::channel(String::new());
    let (interrupt, mut interrupted) = watch::channel(false);
    let mut live = if bootstrap.settings.provider.is_live() {
        match Live::connect(
            &bootstrap.settings,
            outgoing.clone(),
            interrupt.clone(),
            notices.clone(),
            transcripts.clone(),
            bootstrap.listen_first,
        )
        .await
        {
            Ok(live) => Some(live),
            Err(error) => {
                send(&mut wire, &brain_error(error)).await?;
                return Ok(());
            }
        }
    } else {
        None
    };
    let allow_screen = bootstrap.settings.share_image
        && !matches!(bootstrap.settings.provider, crate::Provider::Demo);
    let mut screen = None;
    let mut voice: Option<VoiceCapture> = None;
    let mut audio_in = None;
    let mut observed = false;
    let mut audio_out = 0;
    let mut can_reconnect = !bootstrap.listen_first;
    let clock = Instant::now();
    loop {
        let event = tokio::select! {
            biased;
            Ok(_) = interrupted.wait_for(|value| *value), if live.is_some() => {
                send(&mut wire, &BrainEvent::Interrupted).await?;
                return Ok(());
            },
            event = async {
                tokio::select! {
                    Some(payload) = media.recv(), if live.is_some() => LiveIo::Audio(payload),
                    Ok(()) = transcript.changed(), if live.is_some() => LiveIo::Transcript(transcript.borrow_and_update().clone()),
                    incoming = receive_message(&mut wire) => LiveIo::Frame(incoming),
                }
            } => event,
        };
        let incoming = match event {
            LiveIo::Audio(payload) => {
                send_live_audio(&mut wire, &payload, &mut audio_out, clock).await?;
                continue;
            }
            LiveIo::Frame(incoming) => incoming?,
            LiveIo::Transcript(text) => {
                send(&mut wire, &BrainEvent::LiveTranscript { text }).await?;
                continue;
            }
            LiveIo::Candidate(_) | LiveIo::Notice(_) => unreachable!(),
        };
        let Some(message) = incoming else { break };
        let event: ClientEvent = match message {
            Message::Text(data) => serde_json::from_str(data.as_str())?,
            Message::Binary(data) => {
                let frame = Frame::decode(&data)?;
                match frame.kind {
                    Kind::ScreenJpeg if allow_screen => {
                        let result = update_screen(&mut screen, frame, live.as_ref()).await;
                        if let Err(error) = result {
                            if !error.is::<LiveDisconnected>() {
                                return Err(error);
                            }
                        }
                    }
                    Kind::AudioIn if live.is_some() => {
                        audio_in = Some(media_order(frame, audio_in)?);
                        if observed {
                            live.as_ref().unwrap().audio(frame.payload).await?;
                        }
                    }
                    Kind::AudioIn => voice
                        .as_mut()
                        .context("Audio frame outside a capture")?
                        .receive(frame)?,
                    _ => bail!("Unexpected media stream"),
                }
                continue;
            }
            _ => bail!("Unexpected brain message frame"),
        };
        let event = match event {
            ClientEvent::VoiceStart => {
                let response = match Speech::new(&bootstrap.settings) {
                    Ok(speech) => {
                        voice = Some(VoiceCapture {
                            speech,
                            pcm: Vec::new(),
                            previous: None,
                        });
                        BrainEvent::VoiceReady
                    }
                    Err(err) => brain_error(err),
                };
                send(&mut wire, &response).await?;
                continue;
            }
            ClientEvent::VoiceTranscript { final_segment } => {
                let response = if let Some(capture) = voice.as_ref() {
                    match capture.speech.transcribe(&capture.pcm).await {
                        Ok(text) => BrainEvent::Transcript { text },
                        Err(err) => brain_error(err),
                    }
                } else {
                    brain_error(anyhow::anyhow!("Voice capture is not active"))
                };
                if final_segment {
                    voice = None;
                }
                send(&mut wire, &response).await?;
                continue;
            }
            ClientEvent::VoiceRequestDecision { text } => {
                let response = match voice.as_ref() {
                    Some(capture) => match capture
                        .speech
                        .request_decision(&bootstrap.settings.model, &text)
                        .await
                    {
                        Ok(decision) => BrainEvent::VoiceRequestDecision {
                            for_me: decision.for_me,
                            request_complete: decision.request_complete,
                        },
                        Err(err) => brain_error(err),
                    },
                    None => brain_error(anyhow::anyhow!("Voice capture is not active")),
                };
                send(&mut wire, &response).await?;
                continue;
            }
            ClientEvent::Speak { text } => {
                let spoken = match Speech::new(&bootstrap.settings) {
                    Ok(speech) => speech.synthesize(&text).await,
                    Err(err) => Err(err),
                };
                let response = match spoken {
                    Ok(pcm) => {
                        for (index, payload) in pcm.chunks(MAX_AUDIO_BYTES).enumerate() {
                            let sequence = index as u32 + 1;
                            let frame = Frame {
                                kind: Kind::VoiceOut,
                                timestamp: index as f64,
                                sequence,
                                payload,
                            }
                            .encode()?;
                            wire.send(Message::Binary(frame.into())).await?;
                        }
                        BrainEvent::Spoken
                    }
                    Err(err) => brain_error(err),
                };
                send(&mut wire, &response).await?;
                continue;
            }
            event => event,
        };
        let ClientEvent::Observe {
            request,
            mut observation,
            screen_sequence,
            receipts,
        } = event
        else {
            bail!("Unexpected client handshake");
        };
        ensure!(
            observation.jpeg.is_none(),
            "Screen data must use binary framing"
        );
        observation.jpeg = screen_sequence
            .map(|sequence| {
                screen
                    .as_ref()
                    .filter(|frame| frame.sequence == sequence)
                    .map(|frame| frame.jpeg.clone())
                    .context("Observation references an unavailable frame")
            })
            .transpose()?;
        let history: Vec<_> = receipts
            .into_iter()
            .map(|r| Receipt {
                intent: r.intent,
                status: r.status,
            })
            .collect();
        observed = true;
        let candidate = if live.is_some() {
            loop {
                let result = {
                    let provider = live.as_ref().expect("Live provider");
                    let plan = provider.candidate(&request, &observation, &history);
                    tokio::pin!(plan);
                    loop {
                        tokio::select! {
                            biased;
                            Ok(_) = interrupted.wait_for(|value| *value) => {
                                send(&mut wire, &BrainEvent::Interrupted).await?;
                                return Ok(());
                            }
                            event = async {
                                tokio::select! {
                                    Some(payload) = media.recv() => LiveIo::Audio(payload),
                                    Some(text) = notice.recv() => LiveIo::Notice(text),
                                    Ok(()) = transcript.changed() => LiveIo::Transcript(transcript.borrow_and_update().clone()),
                                    candidate = &mut plan => LiveIo::Candidate(candidate),
                                    frame = receive_message(&mut wire) => LiveIo::Frame(frame),
                                }
                            } => match event {
                                LiveIo::Audio(payload) => send_live_audio(&mut wire, &payload, &mut audio_out, clock).await?,
                                LiveIo::Notice(text) => send(&mut wire, &BrainEvent::LiveNotice { text }).await?,
                                LiveIo::Transcript(text) => send(&mut wire, &BrainEvent::LiveTranscript { text }).await?,
                                LiveIo::Candidate(candidate) => break candidate,
                                LiveIo::Frame(frame) => match frame? {
                                    Some(Message::Binary(bytes)) => {
                                        let frame = Frame::decode(&bytes)?;
                                        match frame.kind {
                                            Kind::ScreenJpeg if allow_screen => {
                                                if let Err(error) = update_screen(&mut screen, frame, Some(provider)).await {
                                                    break Err(error);
                                                }
                                            }
                                            Kind::AudioIn => {
                                                audio_in = Some(media_order(frame, audio_in)?);
                                                if let Err(error) = provider.audio(frame.payload).await { break Err(error); }
                                            }
                                            _ => bail!("Unexpected media during a Live action"),
                                        }
                                    }
                                    None => return Ok(()),
                                    _ => bail!("Unexpected control during a Live action"),
                                },
                            },
                        }
                    }
                };
                if result
                    .as_ref()
                    .is_err_and(|error| error.is::<LiveDisconnected>())
                {
                    if !can_reconnect || audio_in.is_some() || *interrupted.borrow() {
                        break Err(anyhow::anyhow!(
                            "Live connection dropped. Restart Live and repeat any spoken instruction."
                        ));
                    }
                    can_reconnect = false;
                    drop(live.take());
                    while media.try_recv().is_ok() {}
                    while notice.try_recv().is_ok() {}
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    let replacement = match Live::connect(
                        &bootstrap.settings,
                        outgoing.clone(),
                        interrupt.clone(),
                        notices.clone(),
                        transcripts.clone(),
                        false,
                    )
                    .await
                    {
                        Ok(replacement) => replacement,
                        Err(error) => break Err(error),
                    };
                    if let Some(frame) = &screen {
                        if let Err(error) = replacement.screen(&frame.jpeg).await {
                            break Err(error);
                        }
                    }
                    live = Some(replacement);
                    send(
                        &mut wire,
                        &BrainEvent::LiveNotice {
                            text: "Live reconnected. Replanning from the current observation."
                                .into(),
                        },
                    )
                    .await?;
                    continue;
                }
                break result;
            }
        } else {
            planner
                .context("Missing planner")?
                .candidate(&request, &observation, &history)
                .await
        };
        if *interrupted.borrow() {
            send(&mut wire, &BrainEvent::Interrupted).await?;
            return Ok(());
        }
        while let Ok(text) = notice.try_recv() {
            send(&mut wire, &BrainEvent::LiveNotice { text }).await?;
        }
        let response = match candidate.and_then(|candidate| {
            let line = command::encode(&candidate.action).context("Cannot encode brain command")?;
            Ok(BrainEvent::Command {
                line,
                decision: candidate.decision,
            })
        }) {
            Ok(event) => event,
            Err(error) => brain_error(error),
        };
        send(&mut wire, &response).await?;
    }
    Ok(())
}

async fn send_live_audio<S: AsyncRead + AsyncWrite + Unpin>(
    wire: &mut WebSocketStream<S>,
    payload: &[u8],
    sequence: &mut u32,
    clock: Instant,
) -> Result<()> {
    *sequence = sequence
        .checked_add(1)
        .context("Live audio sequence overflow")?;
    let bytes = Frame {
        kind: Kind::VoiceOut,
        timestamp: clock.elapsed().as_secs_f64(),
        sequence: *sequence,
        payload,
    }
    .encode()?;
    wire.send(Message::Binary(bytes.into())).await?;
    Ok(())
}

async fn update_screen(
    screen: &mut Option<ScreenFrame>,
    frame: Frame<'_>,
    live: Option<&Live>,
) -> Result<()> {
    let updated = ScreenFrame::receive(frame, screen.as_ref())?;
    *screen = Some(updated);
    if let Some(live) = live {
        live.screen(&screen.as_ref().expect("updated frame").jpeg)
            .await?;
    }
    Ok(())
}

fn brain_error(error: anyhow::Error) -> BrainEvent {
    BrainEvent::Error {
        message: error.to_string(),
    }
}

struct VoiceCapture {
    speech: Speech,
    pcm: Vec<u8>,
    previous: Option<(u32, f64)>,
}

impl VoiceCapture {
    fn receive(&mut self, frame: Frame<'_>) -> Result<()> {
        ensure!(
            self.pcm.len() + frame.payload.len() <= MAX_CAPTURE_BYTES,
            "Voice capture exceeds 30 seconds"
        );
        self.previous = Some(media_order(frame, self.previous)?);
        self.pcm.extend_from_slice(frame.payload);
        Ok(())
    }
}

fn media_order(frame: Frame<'_>, previous: Option<(u32, f64)>) -> Result<(u32, f64)> {
    ensure!(
        match previous {
            Some((sequence, timestamp)) =>
                sequence.checked_add(1) == Some(frame.sequence) && timestamp <= frame.timestamp,
            None => frame.sequence == 1,
        },
        "Out-of-order audio frame"
    );
    Ok((frame.sequence, frame.timestamp))
}

struct ScreenFrame {
    sequence: u32,
    timestamp: f64,
    jpeg: String,
}

impl ScreenFrame {
    fn receive(frame: Frame<'_>, previous: Option<&Self>) -> Result<Self> {
        ensure!(
            previous.is_none_or(|old| frame.sequence > old.sequence && frame.timestamp >= old.timestamp),
            "Stale screen frame"
        );
        Ok(Self {
            sequence: frame.sequence,
            timestamp: frame.timestamp,
            jpeg: STANDARD.encode(frame.payload),
        })
    }
}

async fn send<S: AsyncRead + AsyncWrite + Unpin>(
    wire: &mut WebSocketStream<S>,
    value: &impl Serialize,
) -> Result<()> {
    wire.send(Message::Text(serde_json::to_string(value)?.into()))
        .await?;
    Ok(())
}

async fn receive<S: AsyncRead + AsyncWrite + Unpin, T: DeserializeOwned>(
    wire: &mut WebSocketStream<S>,
) -> Result<T> {
    match receive_message(wire).await? {
        Some(Message::Text(data)) => Ok(serde_json::from_str(data.as_str())?),
        None => Err(ConnectionClosed.into()),
        _ => bail!("Unexpected brain message frame"),
    }
}

#[derive(Debug)]
struct ConnectionClosed;

impl std::fmt::Display for ConnectionClosed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Brain connection closed")
    }
}

impl std::error::Error for ConnectionClosed {}

fn connection_lost(error: &anyhow::Error) -> bool {
    use tokio_tungstenite::tungstenite::{Error, error::ProtocolError};
    error.is::<ConnectionClosed>()
        || matches!(
            error.downcast_ref::<Error>(),
            Some(
                Error::ConnectionClosed
                    | Error::AlreadyClosed
                    | Error::Io(_)
                    | Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)
            )
        )
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    use tokio_tungstenite::tungstenite::{Error, error::ProtocolError};

    #[test]
    fn only_transport_disconnects_trigger_a_planning_restart() {
        assert!(connection_lost(&ConnectionClosed.into()));
        assert!(connection_lost(
            &Error::Protocol(ProtocolError::ResetWithoutClosingHandshake).into()
        ));
        assert!(!connection_lost(&anyhow::anyhow!(
            "Provider refused the request"
        )));
    }
}

async fn receive_message<S: AsyncRead + AsyncWrite + Unpin>(
    wire: &mut WebSocketStream<S>,
) -> Result<Option<Message>> {
    loop {
        match wire.next().await.transpose()? {
            Some(Message::Ping(_) | Message::Pong(_)) => wire.flush().await?,
            Some(Message::Close(_)) | None => return Ok(None),
            frame => return Ok(frame),
        }
    }
}
