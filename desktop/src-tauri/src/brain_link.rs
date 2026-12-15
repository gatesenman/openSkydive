use crate::Settings;
use crate::live::Live;
use crate::speech::{MAX_CAPTURE_BYTES, MAX_VOICE_BYTES, Speech};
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
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    process::{Child, ChildStdin, Command},
    sync::{Mutex, watch},
    time::timeout,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, accept_hdr_async, connect_async,
    tungstenite::{
        Message,
        handshake::server::{Request as Upgrade, Response as Upgraded},
    },
};
use uuid::Uuid;

const VERSION: u32 = 1;
const PATH: &str = "/v1/session";
const STARTUP: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize)]
struct Bootstrap {
    settings: Settings,
    client_nonce: Uuid,
    brain_nonce: Uuid,
}

#[derive(Serialize, Deserialize)]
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
    Spoken,
    Error {
        message: String,
    },
}

#[derive(Serialize, Deserialize)]
struct WireReceipt {
    intent: String,
    status: Status,
}

pub struct BrainClient {
    wire: Mutex<ClientWire>,
    screen: watch::Sender<Option<String>>,
    _stdin: ChildStdin,
    _child: Child,
}

struct ClientWire {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    clock: Instant,
    last_screen: Option<(u32, String)>,
    audio_sequence: u32,
}

impl BrainClient {
    pub async fn spawn(settings: Settings) -> Result<Self> {
        let exe = std::env::current_exe()?.with_file_name(if cfg!(windows) {
            "openskydive-brain.exe"
        } else {
            "openskydive-brain"
        });
        Self::spawn_from(&exe, settings).await
    }

    pub async fn spawn_from(exe: &Path, settings: Settings) -> Result<Self> {
        timeout(STARTUP, Self::start(exe, settings))
            .await
            .context("The planning process did not start in time")?
    }

    async fn start(exe: &Path, settings: Settings) -> Result<Self> {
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
        };
        stdin.write_all(&serde_json::to_vec(&bootstrap)?).await?;
        stdin.write_all(b"\n").await?;
        let mut ready = String::new();
        stdout.read_line(&mut ready).await?;
        let port: u16 = ready
            .trim()
            .parse()
            .context("Brain failed to initialize its loopback session")?;
        let (mut wire, _) = connect_async(format!("ws://127.0.0.1:{port}{PATH}")).await?;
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
            wire: Mutex::new(ClientWire {
                socket: wire,
                clock: Instant::now(),
                last_screen: None,
                audio_sequence: 0,
            }),
            screen: watch::channel(None).0,
            _stdin: stdin,
            _child: child,
        })
    }

    pub async fn offer_live_screen(&self, jpeg: String) -> Result<()> {
        self.screen.send_replace(Some(jpeg));
        if let Ok(mut wire) = self.wire.try_lock() {
            self.flush_live_screen(&mut wire).await?;
        }
        Ok(())
    }

    async fn flush_live_screen(&self, wire: &mut ClientWire) -> Result<()> {
        let mut frame = None;
        self.screen.send_if_modified(|current| {
            frame = current.take();
            frame.is_some()
        });
        if let Some(frame) = frame {
            wire.send_screen(frame).await?;
        }
        Ok(())
    }

    pub async fn start_voice(&self) -> Result<()> {
        let mut wire = self.wire.lock().await;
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
        let mut wire = self.wire.lock().await;
        let sequence = wire
            .audio_sequence
            .checked_add(1)
            .context("Audio sequence overflow")?;
        let frame = Frame {
            kind: Kind::AudioIn,
            timestamp: wire.clock.elapsed().as_secs_f64(),
            sequence,
            payload,
        }
        .encode()?;
        wire.socket.send(Message::Binary(frame.into())).await?;
        wire.audio_sequence = sequence;
        Ok(())
    }

    pub async fn transcript(&self, final_segment: bool) -> Result<String> {
        let mut wire = self.wire.lock().await;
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

    pub async fn speak(&self, text: String) -> Result<Vec<u8>> {
        let mut wire = self.wire.lock().await;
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
        let mut wire = self.wire.lock().await;
        let mut camera = self.screen.subscribe();
        self.flush_live_screen(&mut wire).await?;
        let mut observation = observation.clone();
        let screen_sequence = match observation.jpeg.take() {
            Some(jpeg) => Some(wire.send_screen(jpeg).await?),
            None => None,
        };
        send(
            &mut wire.socket,
            &ClientEvent::Observe {
                request: request.clone(),
                observation,
                screen_sequence,
                receipts: history
                    .iter()
                    .map(|r| WireReceipt {
                        intent: r.intent.clone(),
                        status: r.status,
                    })
                    .collect(),
            },
        )
        .await?;
        let reply = loop {
            tokio::select! {
                reply = receive(&mut wire.socket) => break reply?,
                _ = camera.changed() => self.flush_live_screen(&mut wire).await?,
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

impl ClientWire {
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

pub fn serve(runtime: tokio::runtime::Runtime) -> Result<()> {
    let mut stdin = std::io::stdin().lock();
    let mut config = String::new();
    stdin.read_line(&mut config)?;
    let bootstrap: Bootstrap = serde_json::from_str(&config)?;
    std::thread::spawn(|| {
        let _ = std::io::stdin().lock().read_line(&mut String::new());
        std::process::exit(0);
    });
    drop(stdin);
    runtime.block_on(async {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let planner = (!bootstrap.settings.provider.is_live())
            .then(|| bootstrap.settings.planner())
            .transpose()?;
        println!("{}", listener.local_addr()?.port());
        std::io::stdout().flush()?;
        let mut wire = timeout(STARTUP, async {
            loop {
                let (stream, _) = listener.accept().await?;
                let session = timeout(Duration::from_secs(1), async {
                    let mut wire =
                        accept_hdr_async(stream, |request: &Upgrade, response: Upgraded| {
                            if request.uri().path() != PATH
                                || request.headers().contains_key("origin")
                            {
                                return Err(Upgraded::builder()
                                    .status(403)
                                    .body(None)
                                    .expect("valid response"));
                            }
                            Ok(response)
                        })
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
        })
        .await??;
        drop(listener);
        let live = if bootstrap.settings.provider.is_live() {
            match Live::connect(&bootstrap.settings).await {
                Ok(live) => Some(live),
                Err(error) => {
                    send(&mut wire, &brain_error(error)).await?;
                    return Ok(());
                }
            }
        } else { None };
        let allow_screen = bootstrap.settings.share_image
            && !matches!(bootstrap.settings.provider, crate::Provider::Demo);
        let mut screen = None;
        let mut voice: Option<VoiceCapture> = None;
        while let Some(message) = receive_message(&mut wire).await? {
            let event: ClientEvent = match message {
                Message::Text(data) => serde_json::from_str(data.as_str())?,
                Message::Binary(data) => {
                    let frame = Frame::decode(&data)?;
                    match frame.kind {
                        Kind::ScreenJpeg if allow_screen => update_screen(&mut screen, frame, live.as_ref()).await?,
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
            let candidate = if let Some(live) = &live {
                let plan = live.candidate(&request, &observation, &history);
                tokio::pin!(plan);
                loop {
                    tokio::select! {
                        candidate = &mut plan => break candidate,
                        frame = receive_message(&mut wire) => {
                            match frame? {
                                Some(Message::Binary(bytes)) if allow_screen => {
                                    let frame = Frame::decode(&bytes)?;
                                    ensure!(frame.kind == Kind::ScreenJpeg, "Unexpected media during a Live action");
                                    update_screen(&mut screen, frame, Some(live)).await?;
                                }
                                None => return Ok(()),
                                _ => bail!("Unexpected control during a Live action"),
                            }
                        }
                    }
                }
            } else {
                planner.as_ref().context("Missing planner")?.candidate(&request, &observation, &history).await
            };
            let response = match candidate.and_then(|candidate| {
                    let line = command::encode(&candidate.action)
                        .context("Cannot encode brain command")?;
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
    })
}

async fn update_screen(
    screen: &mut Option<ScreenFrame>,
    frame: Frame<'_>,
    live: Option<&Live>,
) -> Result<()> {
    let updated = ScreenFrame::receive(frame, screen.as_ref())?;
    if let Some(live) = live {
        live.screen(&updated.jpeg).await?;
    }
    *screen = Some(updated);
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
        None => bail!("Brain connection closed"),
        _ => bail!("Unexpected brain message frame"),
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
