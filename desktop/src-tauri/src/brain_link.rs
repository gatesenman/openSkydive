use crate::Settings;
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use skydive_brain::{Planner, Receipt};
use skydive_protocol::{Action, Observation, Request, Status};
use std::{
    io::{BufRead, Write},
    net::Ipv4Addr,
    path::Path,
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    process::{Child, ChildStdin, Command},
    sync::Mutex,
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
        receipts: Vec<WireReceipt>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum BrainEvent {
    Hello { version: u32, nonce: Uuid },
    Command { action: Action },
    Error { message: String },
}

#[derive(Serialize, Deserialize)]
struct WireReceipt {
    intent: String,
    status: Status,
}

pub struct BrainClient {
    wire: Mutex<WebSocketStream<MaybeTlsStream<TcpStream>>>,
    _stdin: ChildStdin,
    _child: Child,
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
            wire: Mutex::new(wire),
            _stdin: stdin,
            _child: child,
        })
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
        let mut wire = self.wire.lock().await;
        send(
            &mut wire,
            &ClientEvent::Observe {
                request: request.clone(),
                observation: observation.clone(),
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
        match receive(&mut wire).await? {
            BrainEvent::Command { action } => Ok(action),
            BrainEvent::Error { message } => bail!("{message}"),
            BrainEvent::Hello { .. } => bail!("Unexpected brain handshake"),
        }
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
        let planner = bootstrap.settings.planner()?;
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
        while let Ok(event) = receive(&mut wire).await {
            let ClientEvent::Observe {
                request,
                mut observation,
                receipts,
            } = event
            else {
                bail!("Unexpected client handshake");
            };
            if !bootstrap.settings.share_image
                || matches!(bootstrap.settings.provider, crate::Provider::Demo)
            {
                observation.jpeg = None;
            }
            let history: Vec<_> = receipts
                .into_iter()
                .map(|r| Receipt {
                    intent: r.intent,
                    status: r.status,
                })
                .collect();
            let response = match planner.next(&request, &observation, &history).await {
                Ok(action) => BrainEvent::Command { action },
                Err(error) => BrainEvent::Error {
                    message: error.to_string(),
                },
            };
            send(&mut wire, &response).await?;
        }
        Ok(())
    })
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
    loop {
        match wire.next().await.transpose()? {
            Some(Message::Text(data)) => return Ok(serde_json::from_str(data.as_str())?),
            Some(Message::Ping(_) | Message::Pong(_)) => wire.flush().await?,
            Some(Message::Close(_)) | None => bail!("Brain connection closed"),
            _ => bail!("Unexpected brain message frame"),
        }
    }
}
