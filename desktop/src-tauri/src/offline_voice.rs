use openskydive_desktop::Language;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Manager, State, WebviewWindow, ipc::Channel};
use tokio::{io::AsyncWriteExt, sync::watch};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const FILE: &str = "ggml-base.bin";
const SIZE: u64 = 147_951_465;
const SHA256: &str = "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe";
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.bin";
const CHECKSUM: &str = "Offline voice model verification failed. Download it again.";

#[derive(Default)]
pub struct OfflineVoice {
    download: Mutex<Option<watch::Sender<bool>>>,
    context: Mutex<Option<Arc<WhisperContext>>>,
    inference: Mutex<()>,
}

fn model_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|_| "Could not access offline voice storage.")?
        .join("voice")
        .join(FILE))
}

fn ready(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() == SIZE)
}

fn verified(size: u64, digest: Sha256) -> bool {
    size == SIZE && format!("{:x}", digest.finalize()) == SHA256
}

fn verify_file(path: &Path) -> std::io::Result<bool> {
    let mut input = std::fs::File::open(path)?.take(SIZE + 1);
    let mut digest = Sha256::new();
    let mut buf = [0; 64 * 1024];
    let mut size = 0;
    loop {
        let count = input.read(&mut buf)?;
        if count == 0 {
            break;
        }
        digest.update(&buf[..count]);
        size += count as u64;
    }
    Ok(verified(size, digest))
}

#[tauri::command]
pub fn offline_voice_status(window: WebviewWindow, app: AppHandle) -> Result<bool, String> {
    super::require_main(&window)?;
    Ok(ready(&model_path(&app)?))
}

#[tauri::command]
pub fn offline_voice_cancel(
    window: WebviewWindow,
    offline: State<'_, OfflineVoice>,
) -> Result<(), String> {
    super::require_main(&window)?;
    if let Some(tx) = offline.download.lock().unwrap().as_ref() {
        tx.send_replace(true);
    }
    Ok(())
}

#[tauri::command]
pub async fn offline_voice_download(
    window: WebviewWindow,
    app: AppHandle,
    offline: State<'_, OfflineVoice>,
    progress: Channel<u8>,
) -> Result<(), String> {
    super::require_main(&window)?;
    let path = model_path(&app)?;
    let (tx, mut rx) = watch::channel(false);
    {
        let mut current = offline.download.lock().unwrap();
        if current.is_some() {
            return Err("An offline voice download is already running.".into());
        }
        *current = Some(tx);
    }
    struct Reset<'a>(&'a Mutex<Option<watch::Sender<bool>>>);
    impl Drop for Reset<'_> {
        fn drop(&mut self) {
            self.0.lock().unwrap().take();
        }
    }
    let _reset = Reset(&offline.download);
    let temp = path.with_extension(format!("{}.part", uuid::Uuid::new_v4()));
    struct Remove(PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _remove = Remove(temp.clone());
    let result = tokio::select! {
        biased;
        _ = rx.wait_for(|cancelled| *cancelled) => Err("Offline voice download cancelled."),
        result = download(&path, &temp, &progress) => result,
    };
    if result.is_ok() {
        offline.context.lock().unwrap().take();
    }
    result.map_err(str::to_owned)
}

async fn download(path: &Path, temp: &Path, progress: &Channel<u8>) -> Result<(), &'static str> {
    const NETWORK: &str =
        "Could not download the offline voice model. Check your connection and retry.";
    const STORAGE: &str =
        "Could not save the offline voice model. Check available storage and retry.";
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(1800))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            if attempt.previous().len() < 6
                && url.scheme() == "https"
                && matches!(
                    url.host_str(),
                    Some(
                        "huggingface.co"
                            | "us.aws.cdn.hf.co"
                            | "eu.aws.cdn.hf.co"
                            | "cas-bridge.xethub.hf.co"
                            | "cdn-lfs.huggingface.co"
                            | "cdn-lfs-us-1.huggingface.co"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.error("Unexpected Whisper model download location")
            }
        }))
        .build()
        .map_err(|_| NETWORK)?;
    let mut response = client
        .get(URL)
        .send()
        .await
        .map_err(|_| NETWORK)?
        .error_for_status()
        .map_err(|_| NETWORK)?;
    tokio::fs::create_dir_all(path.parent().unwrap())
        .await
        .map_err(|_| STORAGE)?;
    let mut output = tokio::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(temp)
        .await
        .map_err(|_| STORAGE)?;
    let mut hash = Sha256::new();
    let mut count = 0;
    let mut last = 0;
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        count += chunk.len() as u64;
        if count > SIZE {
            return Err(CHECKSUM);
        }
        hash.update(&chunk);
        output.write_all(&chunk).await.map_err(|_| STORAGE)?;
        let percent = (count * 100 / SIZE) as u8;
        if percent > last {
            let _ = progress.send(percent);
            last = percent;
        }
    }
    if !verified(count, hash) {
        return Err(CHECKSUM);
    }
    output.flush().await.map_err(|_| STORAGE)?;
    drop(output);
    tokio::fs::rename(temp, path).await.map_err(|_| STORAGE)
}

pub fn recognize(app: &AppHandle, audio: &[u8], language: Language) -> anyhow::Result<String> {
    let offline = app.state::<OfflineVoice>();
    let _inference = offline.inference.lock().unwrap();
    let context = {
        let mut cached = offline.context.lock().unwrap();
        if let Some(context) = cached.as_ref() {
            context.clone()
        } else {
            let path = model_path(app).map_err(anyhow::Error::msg)?;
            anyhow::ensure!(
                ready(&path),
                "Download the offline voice model in Settings."
            );
            anyhow::ensure!(verify_file(&path).unwrap_or(false), CHECKSUM);
            whisper_rs::install_logging_hooks();
            let mut params = WhisperContextParameters::default();
            params.use_gpu(false);
            let context = Arc::new(
                WhisperContext::new_with_params(&path, params)
                    .map_err(|_| anyhow::Error::msg(CHECKSUM))?,
            );
            *cached = Some(context.clone());
            context
        }
    };
    decode(&context, audio, language)
}

fn samples(pcm: &[u8]) -> Vec<f32> {
    pcm.chunks_exact(6)
        .flat_map(|group| {
            let sample = |i| f32::from(i16::from_le_bytes([group[i], group[i + 1]])) / 32768.0;
            let (a, b, c) = (sample(0), sample(2), sample(4));
            [(2.0 * a + b) / 3.0, (b + 2.0 * c) / 3.0]
        })
        .collect()
}

fn decode(context: &WhisperContext, pcm: &[u8], language: Language) -> anyhow::Result<String> {
    let mut state = context.create_state()?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some(language.code()));
    params.set_n_threads(
        std::thread::available_parallelism()
            .map(|n| n.get().min(4))
            .unwrap_or(1) as i32,
    );
    params.set_no_context(true);
    params.set_no_timestamps(true);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    state.full(params, &samples(pcm))?;
    let text = state
        .as_iter()
        .map(|part| part.to_string())
        .collect::<String>();
    Ok(text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_capture_rate_without_gaps_or_clipping() {
        let pcm: Vec<_> = [i16::MIN, 0, i16::MAX]
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let result = samples(&pcm);
        assert_eq!(result.len(), 2);
        assert!((result[0] + 2.0 / 3.0).abs() < 0.0001);
        assert!((result[1] - 2.0 / 3.0).abs() < 0.0001);
        assert_eq!(samples(&vec![0; 48_000]).len(), 16_000);
    }

    #[test]
    fn rejects_wrong_digest_even_at_the_expected_length() {
        assert!(!verified(SIZE, Sha256::new()));
    }
}
