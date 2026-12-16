use openskydive_desktop::model_catalog::local_base;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Mutex, time::Duration};
use tauri::{State, WebviewWindow, ipc::Channel};
use tokio::sync::watch;

const DEFAULT_HOST: &str = "http://127.0.0.1:11434";
const DOWNLOAD_PAGE: &str = "https://ollama.com/download";
const SMALL: &str = "qwen2.5vl:3b";
const LARGE: &str = "qwen2.5vl:7b";

#[derive(Default)]
pub struct Operation(Mutex<Option<watch::Sender<bool>>>);

struct Active<'a>(&'a Operation);

impl Operation {
    fn begin(&self) -> Result<(Active<'_>, watch::Receiver<bool>), &'static str> {
        let mut slot = self.0.lock().unwrap();
        if slot.is_some() {
            return Err("local_busy");
        }
        let (tx, rx) = watch::channel(false);
        *slot = Some(tx);
        Ok((Active(self), rx))
    }
}

impl Drop for Active<'_> {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap() = None;
    }
}

#[derive(Clone, Serialize)]
pub struct Progress {
    stage: &'static str,
    completed: Option<u64>,
    total: Option<u64>,
}

impl Progress {
    fn new(stage: &'static str, completed: Option<u64>, total: Option<u64>) -> Self {
        Self {
            stage,
            completed,
            total,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Hardware {
    ram: Option<u64>,
    vram: Option<u64>,
    disk: Option<u64>,
}

impl Hardware {
    fn recommendation(&self) -> (&'static str, u64) {
        if self.ram.is_some_and(|ram| ram >= 16 << 30)
            || self.vram.is_some_and(|vram| vram >= 8 << 30)
        {
            (LARGE, 6_000_000_000)
        } else {
            (SMALL, 3_200_000_000)
        }
    }
}

#[derive(Serialize)]
pub struct LocalStatus {
    installed: bool,
    reachable: bool,
    automatic_install: bool,
    managed_host: bool,
    model: &'static str,
    bytes: u64,
    model_installed: bool,
    hardware: Hardware,
}

fn api_url(endpoint: &str) -> Result<Url, &'static str> {
    local_base(if endpoint.trim().is_empty() {
        DEFAULT_HOST
    } else {
        endpoint.trim()
    })
    .map_err(|_| "local_address")
}

fn managed_host(endpoint: &str) -> bool {
    api_url(endpoint).is_ok_and(|url| url.scheme() == "http" && url.port() == Some(11434))
}

fn client() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .build()
        .expect("static local HTTP configuration")
}

async fn tags(client: &Client, base: &Url) -> Result<Vec<String>, &'static str> {
    #[derive(Deserialize)]
    struct Tag {
        name: String,
    }
    #[derive(Deserialize)]
    struct Tags {
        models: Vec<Tag>,
    }
    let mut response = client
        .get(base.join("api/tags").unwrap())
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .map_err(|_| "local_unreachable")?
        .error_for_status()
        .map_err(|_| "local_unreachable")?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "local_unreachable")? {
        if body.len() + chunk.len() > 1024 * 1024 {
            return Err("local_unreachable");
        }
        body.extend_from_slice(&chunk);
    }
    let tags = serde_json::from_slice::<Tags>(&body).map_err(|_| "local_unreachable")?;
    Ok(tags.models.into_iter().map(|tag| tag.name).collect())
}

fn ollama_binary() -> Option<PathBuf> {
    let executable = if cfg!(windows) {
        "ollama.exe"
    } else {
        "ollama"
    };
    let mut paths = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        paths.extend(
            std::env::split_paths(&path)
                .filter(|path| path.is_absolute())
                .map(|path| path.join(executable)),
        );
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("LOCALAPPDATA") {
        paths.push(
            PathBuf::from(appdata)
                .join("Programs")
                .join("Ollama")
                .join(executable),
        );
    }
    #[cfg(target_os = "macos")]
    paths.push(PathBuf::from(
        "/Applications/Ollama.app/Contents/Resources/ollama",
    ));
    #[cfg(target_os = "linux")]
    paths.extend(["/usr/local/bin/ollama", "/usr/bin/ollama"].map(PathBuf::from));
    paths.into_iter().find(|path| path.is_file())
}

#[cfg(windows)]
fn powershell() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut command = std::process::Command::new(
        PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"),
    );
    command.creation_flags(0x08000000).args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
    ]);
    command
}

fn hardware() -> Hardware {
    #[cfg(windows)]
    {
        let command = r#"
          $ram = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
          $vram = $null
          $nvidia = Get-Command nvidia-smi.exe -ErrorAction SilentlyContinue
          if ($nvidia) {
            $max = & $nvidia.Source --query-gpu=memory.total --format=csv,noheader,nounits 2>$null |
              ForEach-Object { if ($_ -match '^\s*(\d+)\s*$') { [long]$Matches[1] } } | Measure-Object -Maximum
            if ($max.Maximum) { $vram = [long]$max.Maximum * 1MB }
          }
          if (!$vram) {
            $value = (Get-CimInstance Win32_VideoController | Measure-Object -Property AdapterRAM -Maximum).Maximum
            if ($value -and $value -lt 4GB) { $vram = [long]$value }
          }
          $models = if ($env:OLLAMA_MODELS) { $env:OLLAMA_MODELS } else { Join-Path $HOME '.ollama\models' }
          $disk = [IO.DriveInfo]::new([IO.Path]::GetPathRoot([IO.Path]::GetFullPath($models))).AvailableFreeSpace
          @{ram=$ram; vram=$vram; disk=$disk} | ConvertTo-Json -Compress"#;
        return powershell()
            .arg(command)
            .output()
            .ok()
            .and_then(|output| serde_json::from_slice(&output.stdout).ok())
            .unwrap_or_default();
    }
    #[cfg(target_os = "linux")]
    {
        let ram = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|mem| {
                mem.lines().find_map(|line| {
                    line.strip_prefix("MemTotal:")?
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()?
                        .checked_mul(1024)
                })
            });
        Hardware {
            ram,
            ..Hardware::default()
        }
    }
    #[cfg(target_os = "macos")]
    {
        let ram = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()
            .and_then(|output| String::from_utf8_lossy(&output.stdout).trim().parse().ok());
        Hardware {
            ram,
            ..Hardware::default()
        }
    }
}

#[tauri::command]
pub async fn local_status(window: WebviewWindow, endpoint: String) -> Result<LocalStatus, String> {
    super::require_main(&window)?;
    let base = api_url(&endpoint)?;
    let (models, detection) = tokio::join!(
        async { tags(&client(), &base).await },
        tokio::task::spawn_blocking(|| (ollama_binary().is_some(), hardware()))
    );
    let (installed, hardware) = detection.unwrap_or_default();
    let (recommended, bytes) = hardware.recommendation();
    Ok(LocalStatus {
        installed,
        reachable: models.is_ok(),
        automatic_install: cfg!(windows),
        managed_host: managed_host(&endpoint),
        model: recommended,
        bytes,
        model_installed: models.is_ok_and(|tags| tags.iter().any(|tag| tag == recommended)),
        hardware,
    })
}

async fn wait_for_service() -> Result<(), &'static str> {
    let client = client();
    let base = api_url("")?;
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if tags(&client, &base).await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await
    .map_err(|_| "local_unreachable")
}

async fn start_service() -> Result<(), &'static str> {
    if tags(&client(), &api_url("")?).await.is_ok() {
        return Ok(());
    }
    let binary = ollama_binary().ok_or("local_not_installed")?;
    let mut command = tokio::process::Command::new(binary);
    command
        .arg("serve")
        .env("OLLAMA_HOST", DEFAULT_HOST)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    command.spawn().map_err(|_| "local_unreachable")?;
    wait_for_service().await
}

#[tauri::command]
pub async fn local_start(
    window: WebviewWindow,
    operation: State<'_, Operation>,
) -> Result<(), String> {
    super::require_main(&window)?;
    let (_guard, _) = operation.begin()?;
    Ok(start_service().await?)
}

#[derive(Deserialize)]
struct PullEvent {
    status: Option<String>,
    error: Option<String>,
    completed: Option<u64>,
    total: Option<u64>,
}

fn pull_event(line: &[u8]) -> Result<(Progress, bool), &'static str> {
    let event: PullEvent = serde_json::from_slice(line).map_err(|_| "local_invalid_response")?;
    if let Some(error) = event.error {
        let error = error.to_ascii_lowercase();
        return Err(
            if error.contains("no space")
                || error.contains("disk full")
                || error.contains("not enough space")
            {
                "local_disk"
            } else if ["connection", "timeout", "network", "dial tcp", "lookup"]
                .iter()
                .any(|term| error.contains(term))
            {
                "local_registry"
            } else {
                "local_pull_failed"
            },
        );
    }
    let status = event.status.ok_or("local_invalid_response")?;
    let success = status == "success";
    let stage = if status.starts_with("pulling") {
        "downloading"
    } else {
        "verifying"
    };
    Ok((
        Progress::new(
            if success { "ready" } else { stage },
            event.completed,
            event.total,
        ),
        success,
    ))
}

async fn pull(
    client: &Client,
    base: &Url,
    model: &str,
    mut cancelled: watch::Receiver<bool>,
    report: impl Fn(Progress) -> bool,
) -> Result<(), &'static str> {
    let download = async {
        let request = client
            .post(base.join("api/pull").unwrap())
            .json(&serde_json::json!({"model":model,"stream":true}));
        let mut response = tokio::time::timeout(Duration::from_secs(180), request.send())
            .await
            .map_err(|_| "local_registry")?
            .map_err(|_| "local_unreachable")?;
        if !response.status().is_success() {
            let mut body = Vec::new();
            while let Some(chunk) = tokio::time::timeout(Duration::from_secs(10), response.chunk())
                .await
                .map_err(|_| "local_registry")?
                .map_err(|_| "local_unreachable")?
            {
                if body.len() + chunk.len() > 64 * 1024 {
                    return Err("local_pull_failed");
                }
                body.extend_from_slice(&chunk);
            }
            return Err(pull_event(&body).err().unwrap_or("local_pull_failed"));
        }
        let mut line = Vec::new();
        while let Some(chunk) = tokio::time::timeout(Duration::from_secs(180), response.chunk())
            .await
            .map_err(|_| "local_registry")?
            .map_err(|_| "local_unreachable")?
        {
            for &byte in chunk.as_ref() {
                if byte != b'\n' {
                    if line.len() == 64 * 1024 {
                        return Err("local_invalid_response");
                    }
                    line.push(byte);
                    continue;
                }
                if line.iter().all(u8::is_ascii_whitespace) {
                    line.clear();
                    continue;
                }
                let (event, done) = pull_event(&line)?;
                line.clear();
                if !report(event) {
                    return Err("local_cancelled");
                }
                if done {
                    return Ok(());
                }
            }
        }
        if !line.is_empty() {
            let (event, done) = pull_event(&line)?;
            if !report(event) {
                return Err("local_cancelled");
            }
            if done {
                return Ok(());
            }
        }
        Err("local_invalid_response")
    };
    tokio::select! {
        biased;
        _ = cancelled.wait_for(|value| *value) => Err("local_cancelled"),
        result = tokio::time::timeout(Duration::from_secs(6 * 3600), download) => result.map_err(|_| "local_registry")?,
    }
}

#[tauri::command]
pub async fn local_pull(
    window: WebviewWindow,
    operation: State<'_, Operation>,
    endpoint: String,
    model: String,
    progress: Channel<Progress>,
) -> Result<(), String> {
    super::require_main(&window)?;
    let base = api_url(&endpoint)?;
    if !matches!(model.as_str(), SMALL | LARGE) {
        return Err("local_pull_failed".into());
    }
    let (_guard, cancelled) = operation.begin()?;
    // The service reports actual storage errors; existing cached layers can make a full-size preflight misleading.
    Ok(pull(&client(), &base, &model, cancelled, |event| {
        progress.send(event).is_ok()
    })
    .await?)
}

#[tauri::command]
pub fn local_cancel(window: WebviewWindow, operation: State<'_, Operation>) -> Result<(), String> {
    super::require_main(&window)?;
    if let Some(cancel) = operation.0.lock().unwrap().as_ref() {
        cancel.send_replace(true);
    }
    Ok(())
}

#[tauri::command]
pub async fn local_install(
    window: WebviewWindow,
    operation: State<'_, Operation>,
    progress: Channel<Progress>,
) -> Result<(), String> {
    super::require_main(&window)?;
    let (_guard, _) = operation.begin()?;
    #[cfg(windows)]
    {
        if ollama_binary().is_none() {
            install_windows(progress).await?;
        }
        Ok(start_service().await?)
    }
    #[cfg(not(windows))]
    {
        let _ = progress;
        Err("local_manual_install".into())
    }
}

#[cfg(windows)]
async fn install_windows(progress: Channel<Progress>) -> Result<(), &'static str> {
    use tokio::io::AsyncWriteExt;
    const LIMIT: u64 = 3 * 1024 * 1024 * 1024;
    const INSTALLER: &str = "https://ollama.com/download/OllamaSetup.exe";
    struct Download(PathBuf);
    impl Drop for Download {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = std::env::temp_dir().join(format!("openskydive-ollama-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir(&dir)
        .await
        .map_err(|_| "local_disk")?;
    let dir = Download(dir);
    let file = dir.0.join("OllamaSetup.exe");
    let client = Client::builder()
        .timeout(Duration::from_secs(1800))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            let approved = url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none()
                && match url.host_str() {
                    Some("github.com") => {
                        url.path().starts_with("/ollama/ollama/releases/")
                            && url.path().ends_with("/OllamaSetup.exe")
                    }
                    Some("release-assets.githubusercontent.com") => url
                        .path()
                        .starts_with("/github-production-release-asset/658928958/"),
                    _ => false,
                };
            if approved && attempt.previous().len() < 6 {
                attempt.follow()
            } else {
                attempt.error("Unexpected Ollama download redirect")
            }
        }))
        .build()
        .map_err(|_| "local_installer_network")?;
    let _ = progress.send(Progress::new("installer_download", None, None));
    let mut response = client
        .get(INSTALLER)
        .send()
        .await
        .map_err(|_| "local_installer_network")?
        .error_for_status()
        .map_err(|_| "local_installer_network")?;
    let total = response.content_length();
    if total.is_some_and(|size| size > LIMIT) {
        return Err("local_installer_network");
    }
    let output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)
        .map_err(|_| "local_disk")?;
    let mut output = tokio::fs::File::from_std(output);
    let mut downloaded = 0;
    let mut last_report = 0;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "local_installer_network")?
    {
        downloaded += chunk.len() as u64;
        if downloaded > LIMIT {
            return Err("local_installer_network");
        }
        output.write_all(&chunk).await.map_err(|_| "local_disk")?;
        if downloaded - last_report >= 4 * 1024 * 1024 {
            let _ = progress.send(Progress::new("installer_download", Some(downloaded), total));
            last_report = downloaded;
        }
    }
    output.flush().await.map_err(|_| "local_disk")?;
    drop(output);
    let _ = progress.send(Progress::new("installing", None, None));
    tokio::task::spawn_blocking(move || {
        let _dir = dir;
        let status = powershell().env("OPENSKYDIVE_OLLAMA_INSTALLER", &file).arg(r#"
          $ErrorActionPreference = 'Stop'
          $file = $env:OPENSKYDIVE_OLLAMA_INSTALLER
          $signature = Get-AuthenticodeSignature -LiteralPath $file
          $publisher = if ($signature.SignerCertificate) { $signature.SignerCertificate.GetNameInfo('SimpleName', $false) }
          if ($signature.Status -ne 'Valid' -or $publisher -ne 'Ollama Inc.') { exit 23 }
          $installer = Start-Process -FilePath $file -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
          exit $installer.ExitCode
        "#).status().map_err(|_| "local_installer_failed")?;
        match status.code() {
            Some(0) => Ok(()),
            Some(23) => Err("local_installer_signature"),
            _ => Err("local_installer_failed"),
        }
    }).await.map_err(|_| "local_installer_failed")?
}

#[tauri::command]
pub fn open_ollama_download(window: WebviewWindow) -> Result<(), String> {
    super::require_main(&window)?;
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(DOWNLOAD_PAGE)
        .spawn()
        .map(drop)
        .map_err(|_| "local_manual_install".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    async fn server(
        path: &'static str,
        body: &'static str,
        stall: bool,
    ) -> (Url, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = api_url(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let size = loop {
                bytes.push(socket.read_u8().await.unwrap());
                if bytes.ends_with(b"\r\n\r\n") {
                    let request = String::from_utf8_lossy(&bytes).to_lowercase();
                    assert!(request.starts_with(path));
                    break request
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length:")?
                                .trim()
                                .parse::<usize>()
                                .ok()
                        })
                        .unwrap_or(0);
                }
            };
            let mut request_body = vec![0; size];
            socket.read_exact(&mut request_body).await.unwrap();
            if size > 0 {
                assert_eq!(
                    serde_json::from_slice::<serde_json::Value>(&request_body).unwrap(),
                    serde_json::json!({"model": SMALL, "stream":true})
                );
            }
            let length = body.len() + usize::from(stall);
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            let (first, rest) = body.split_at(body.len() / 2);
            socket.write_all(first.as_bytes()).await.unwrap();
            socket.write_all(rest.as_bytes()).await.unwrap();
            if stall {
                assert_eq!(socket.read(&mut [0]).await.unwrap(), 0);
            }
        });
        (url, task)
    }

    #[tokio::test]
    async fn detects_tags_and_reads_chunked_pull_progress() {
        let (url, fixture) = server(
            "get /api/tags ",
            r#"{"models":[{"name":"qwen2.5vl:3b"}]}"#,
            false,
        )
        .await;
        assert_eq!(tags(&client(), &url).await.unwrap(), [SMALL]);
        fixture.await.unwrap();
        let (url, fixture) = server("post /api/pull ", "{\"status\":\"pulling blob\",\"completed\":5,\"total\":10}\n{\"status\":\"success\"}\n", false).await;
        let (_tx, rx) = watch::channel(false);
        let progress = Mutex::new(Vec::new());
        pull(&client(), &url, SMALL, rx, |event| {
            progress.lock().unwrap().push(event);
            true
        })
        .await
        .unwrap();
        let progress = progress.into_inner().unwrap();
        assert_eq!(progress[0].completed, Some(5));
        assert_eq!(progress[0].total, Some(10));
        assert_eq!(progress[1].stage, "ready");
        fixture.await.unwrap();
        assert!(api_url("https://example.com").is_err());
        assert_eq!(Hardware::default().recommendation().0, SMALL);
        assert_eq!(
            Hardware {
                vram: Some(8 << 30),
                ..Hardware::default()
            }
            .recommendation()
            .0,
            LARGE
        );
    }

    #[tokio::test]
    async fn maps_storage_errors_and_cancellation_without_reporting_success() {
        let (url, fixture) = server(
            "post /api/pull ",
            "{\"error\":\"no space left on device\"}\n",
            false,
        )
        .await;
        let (_tx, rx) = watch::channel(false);
        assert_eq!(
            pull(&client(), &url, SMALL, rx, |_| panic!(
                "no progress expected"
            ))
            .await,
            Err("local_disk")
        );
        fixture.await.unwrap();
        let (url, fixture) = server(
            "post /api/pull ",
            "{\"status\":\"pulling blob\",\"completed\":5,\"total\":10}\n",
            true,
        )
        .await;
        let (tx, rx) = watch::channel(false);
        assert_eq!(
            pull(&client(), &url, SMALL, rx, |_| {
                tx.send_replace(true);
                true
            })
            .await,
            Err("local_cancelled")
        );
        tokio::time::timeout(Duration::from_secs(3), fixture)
            .await
            .unwrap()
            .unwrap();
    }
}
