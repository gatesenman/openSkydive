use openskydive_desktop::{Provider, Settings, brain_link::BrainClient};
use skydive_brain::{Planner, Receipt};
use skydive_protocol::{Action, Element, Mode, Observation, Rect, Request, Status};

#[cfg(windows)]
#[tokio::test(flavor = "current_thread")]
async fn audio_socket_returns_partial_final_and_spoken_media_from_mock_http() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        time::Duration,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for (path, payload, audio_bytes) in [
            (
                "transcriptions",
                b"{\"text\":\"type testing\"}".as_slice(),
                960_usize,
            ),
            (
                "transcriptions",
                b"{\"text\":\"type testing audio\"}".as_slice(),
                1920,
            ),
            ("speech", &[1, 2, 3, 4], 0),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            assert_eq!(
                request.trim_end(),
                format!("POST /v1/audio/{path} HTTP/1.1")
            );
            let mut length = None;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; length.unwrap()];
            reader.read_exact(&mut body).unwrap();
            if audio_bytes > 0 {
                assert!(body.windows(9).any(|window| window == b"whisper-1"));
                let wav = body
                    .windows(4)
                    .position(|window| window == b"RIFF")
                    .unwrap();
                assert_eq!(&body[wav + 8..wav + 12], b"WAVE");
                assert_eq!(
                    u32::from_le_bytes(body[wav + 24..wav + 28].try_into().unwrap()),
                    24_000
                );
                assert_eq!(
                    u32::from_le_bytes(body[wav + 40..wav + 44].try_into().unwrap()) as usize,
                    audio_bytes
                );
                assert_eq!(
                    &body[wav + 44..wav + 44 + audio_bytes],
                    &vec![1; audio_bytes]
                );
            } else {
                let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(json["input"], "Task done");
                assert_eq!(json["response_format"], "pcm");
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            )
            .unwrap();
            stream.write_all(payload).unwrap();
        }
    });
    let client = BrainClient::spawn_from(
        env!("CARGO_BIN_EXE_openskydive-brain").as_ref(),
        Settings {
            provider: Provider::OpenAi,
            endpoint,
            model: "fixture".into(),
            share_image: false,
            show_image: false,
        },
    )
    .await
    .unwrap();
    client.start_voice().await.unwrap();
    client.audio(&[1; 960]).await.unwrap();
    assert_eq!(client.transcript(false).await.unwrap(), "type testing");
    client.audio(&[1; 960]).await.unwrap();
    assert_eq!(client.transcript(true).await.unwrap(), "type testing audio");
    assert_eq!(
        client.speak("Task done".into()).await.unwrap(),
        [1, 2, 3, 4]
    );
    server.join().unwrap();
}

#[cfg(windows)]
#[tokio::test(flavor = "current_thread")]
async fn binary_screen_frames_reach_mock_provider_only_when_referenced() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        time::Duration,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for expected in [Some("/9j/2Q=="), Some("/9j/2Q=="), None, Some("/9gA/9k=")] {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut length = None;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut bytes = vec![0; length.unwrap()];
            reader.read_exact(&mut bytes).unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let content = &body["messages"][1]["content"];
            if let Some(expected) = expected {
                assert!(
                    content
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|part| part["image_url"]["url"]
                            == format!("data:image/jpeg;base64,{expected}"))
                );
            } else {
                assert!(!content.to_string().contains("image_url"));
            }
            let payload = format!(
                "data: {}\n\n",
                serde_json::json!({
                    "choices": [{"delta": {"content": "{\"kind\":\"done\",\"intent\":\"fixture\"}\n"}}]
                })
            );
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len()).unwrap();
        }
    });
    let client = BrainClient::spawn_from(
        env!("CARGO_BIN_EXE_openskydive-brain").as_ref(),
        Settings {
            provider: Provider::OpenAi,
            endpoint,
            model: "mock".into(),
            share_image: true,
            show_image: false,
        },
    )
    .await
    .unwrap();
    let (request, mut observation) = fixture();
    for (index, image) in [Some("/9j/2Q=="), Some("/9j/2Q=="), None, Some("/9gA/9k=")]
        .into_iter()
        .enumerate()
    {
        observation.snapshot = index.to_string();
        observation.jpeg = image.map(str::to_owned);
        let action = client.plan(&request, &observation).await.unwrap();
        assert!(matches!(action, Action::Done { .. }));
    }
    server.join().unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn companion_plans_successive_steps_over_the_versioned_socket() {
    let client = BrainClient::spawn_from(
        env!("CARGO_BIN_EXE_openskydive-brain").as_ref(),
        Settings {
            provider: Provider::Demo,
            endpoint: String::new(),
            model: String::new(),
            share_image: false,
            show_image: false,
        },
    )
    .await
    .unwrap();
    let (request, observation) = fixture();
    let action = client.plan(&request, &observation).await.unwrap();
    assert!(
        matches!(action, Action::TypeText { element, text, .. } if element == "field" && text == "hello")
    );
    let mut fresh = observation;
    fresh.snapshot = "next".into();
    let action = client
        .next(
            &request,
            &fresh,
            &[Receipt {
                intent: "Type hello".into(),
                status: Status::Verified,
            }],
        )
        .await
        .unwrap();
    assert!(matches!(action, Action::KeyChord { element, .. } if element == "field"));
}

fn fixture() -> (Request, Observation) {
    let request = Request {
        mode: Mode::Drive,
        window: "fixture".into(),
        request: "type and select hello".into(),
    };
    let observation = Observation {
        window: request.window.clone(),
        snapshot: "first".into(),
        width: 80,
        height: 24,
        jpeg: None,
        elements: vec![Element {
            id: "field".into(),
            parent: None,
            role: "edit".into(),
            label: "Editor".into(),
            enabled: true,
            editable: true,
            rect: Rect {
                x: 1,
                y: 1,
                width: 50,
                height: 20,
            },
            value: Some(String::new()),
        }],
    };
    (request, observation)
}
