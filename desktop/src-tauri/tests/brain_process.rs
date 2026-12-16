use openskydive_desktop::{Provider, Settings, brain_link::BrainClient};
use skydive_brain::{Planner, Receipt};
use skydive_protocol::{Action, Element, Mode, Observation, Rect, Request, Status};

#[cfg(windows)]
#[tokio::test]
async fn live_replans_typed_task_after_mock_is_killed() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use std::{sync::Arc, time::Duration};
    use tokio::{net::TcpListener, sync::oneshot, time::timeout};
    use tokio_tungstenite::{accept_async, tungstenite::Message};

    timeout(Duration::from_secs(12), async {
        let listener = Arc::new(TcpListener::bind("127.0.0.1:0").await.unwrap());
        let endpoint = format!("ws://{}/mock", listener.local_addr().unwrap());
        let (received, planning) = oneshot::channel();
        let first_listener = listener.clone();
        let first = tokio::spawn(async move {
            let (tcp, _) = first_listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            assert!(ws.next().await.unwrap().unwrap().into_text().unwrap().contains("session.update"));
            ws.send(Message::Text(r#"{"type":"session.updated"}"#.into())).await.unwrap();
            let context = ws.next().await.unwrap().unwrap().into_text().unwrap();
            assert!(context.contains("type and select hello"));
            let _ = ws.next().await.unwrap().unwrap();
            received.send(()).unwrap();
            std::future::pending::<()>().await;
            drop(ws);
        });
        let second = tokio::spawn(async move {
            planning.await.unwrap();
            first.abort();
            assert!(first.await.unwrap_err().is_cancelled());
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            let _ = ws.next().await.unwrap().unwrap();
            ws.send(Message::Text(r#"{"type":"session.updated"}"#.into())).await.unwrap();
            let msg = ws.next().await.unwrap().unwrap().into_text().unwrap();
            let json: Value = serde_json::from_str(&msg).unwrap();
            let context = json["item"]["content"][0]["text"].as_str().unwrap();
            assert!(context.contains("type and select hello") && context.contains("previous verified step"));
            let _ = ws.next().await.unwrap().unwrap();
            let command = json!({
                "type":"response.function_call_arguments.done","call_id":"after-reconnect","name":"propose_action",
                "arguments":json!({"line":"DONE {\"intent\":\"Mock reconnected\"}\n"}).to_string(),
            });
            ws.send(Message::Text(command.to_string().into())).await.unwrap();
        });
        let client = BrainClient::spawn_from(env!("CARGO_BIN_EXE_openskydive-brain").as_ref(), Settings {
            provider: Provider::OpenAiRealtime, endpoint, model: "mock".into(), share_image: false, show_image: false, language: Default::default(),
        }).await.unwrap();
        let (request, observation) = fixture();
        let candidate = client.next(&request, &observation, &[Receipt {
            intent: "previous verified step".into(), status: Status::Verified,
        }]).await.unwrap();
        assert_eq!(candidate, Action::Done { intent: "Mock reconnected".into() });
        second.await.unwrap();
    }).await.unwrap();
}

#[cfg(windows)]
#[tokio::test(flavor = "current_thread")]
async fn live_mocks_receive_changed_frames_and_tools_use_the_drive_gate() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use skydive_brain::{Run, Step};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };
    use tokio::{
        net::{TcpListener, TcpStream},
        sync::oneshot,
        time::timeout,
    };
    use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

    async fn read(socket: &mut WebSocketStream<TcpStream>) -> Value {
        let message = socket.next().await.unwrap().unwrap();
        serde_json::from_str(message.to_text().unwrap()).unwrap()
    }

    async fn send(socket: &mut WebSocketStream<TcpStream>, value: Value) {
        socket
            .send(Message::Text(value.to_string().into()))
            .await
            .unwrap();
    }

    fn tool(openai: bool, id: &str, name: &str, args: Value) -> Value {
        if openai {
            json!({"type":"response.function_call_arguments.done","call_id":id,"name":name,"arguments":args.to_string()})
        } else {
            json!({"toolCall":{"functionCalls":[{"id":id,"name":name,"args":args}]}})
        }
    }

    fn call(openai: bool, id: &str, line: &str) -> Value {
        tool(openai, id, "propose_action", json!({"line":line}))
    }

    for (provider, openai) in [
        (Provider::OpenAiRealtime, true),
        (Provider::GeminiLive, false),
        (Provider::QwenOmni, true),
    ] {
        let qwen = matches!(provider, Provider::QwenOmni);
        let name = match provider {
            Provider::OpenAiRealtime => "openai-realtime",
            Provider::GeminiLive => "gemini-live",
            Provider::QwenOmni => "qwen-omni",
            _ => unreachable!(),
        };
        timeout(Duration::from_secs(12), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("ws://{}/mock", listener.local_addr().unwrap());
            let (ready, planning) = oneshot::channel();
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = accept_async(stream).await.unwrap();
                let setup = read(&mut socket).await;
                if openai {
                    assert_eq!(setup["type"], "session.update");
                    if qwen {
                        assert_eq!(setup["session"]["input_audio_format"], "pcm16");
                        assert_eq!(setup["session"]["turn_detection"]["type"], "server_vad");
                    } else {
                        assert_eq!(setup["session"]["audio"]["input"]["turn_detection"]["type"], "server_vad");
                    }
                    send(&mut socket, json!({"type":"session.updated"})).await;
                } else {
                    assert_eq!(setup["setup"]["model"], "models/mock");
                    assert_eq!(setup["setup"]["realtimeInputConfig"]["automaticActivityDetection"]["disabled"], false);
                    send(&mut socket, json!({"setupComplete":{}})).await;
                }
                let initial = read(&mut socket).await;
                assert!(initial.to_string().contains("/9j/2Q=="));
                if qwen {
                    assert_eq!(initial["type"], "input_image_buffer.append");
                }
                let context = read(&mut socket).await;
                assert!(context.to_string().contains("type and select hello"));
                if openai {
                    assert_eq!(read(&mut socket).await["type"], "response.create");
                }
                ready.send(()).unwrap();
                let first = read(&mut socket).await;
                let second = read(&mut socket).await;
                let (changed, mic) = if first.to_string().contains("/9gA/9k=") {
                    (first, second)
                } else {
                    (second, first)
                };
                assert!(changed.to_string().contains("/9gA/9k="));
                if openai {
                    assert_eq!(mic["type"], "input_audio_buffer.append");
                    if qwen {
                        assert_eq!(changed["type"], "input_image_buffer.append");
                        assert_eq!(mic["audio"], "AQIEBQ==");
                        send(&mut socket, json!({"type":"response.audio.delta","delta":"BQYHCA=="})).await;
                    } else {
                        assert_eq!(mic["audio"], "AQIDBA==");
                        send(&mut socket, json!({"type":"response.output_audio.delta","delta":"BQYHCA=="})).await;
                    }
                } else {
                    assert_eq!(mic["realtimeInput"]["audio"]["mimeType"], "audio/pcm;rate=24000");
                    assert_eq!(mic["realtimeInput"]["audio"]["data"], "AQIDBA==");
                    send(&mut socket, json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm;rate=24000","data":"BQYHCA=="}}]}}})).await;
                }
                send(&mut socket, if openai {
                    json!({"type":"conversation.item.input_audio_transcription.delta","delta":"Click Send"})
                } else {
                    json!({"serverContent":{"inputTranscription":{"text":"Click Send"}}})
                }).await;
                for (name, args) in [
                    ("find", json!({"label":"Send message"})),
                    ("check", json!({"element":"field"})),
                    ("say", json!({"text":"Reading the current window"})),
                    ("task", json!({"op":"status"})),
                ] {
                    send(&mut socket, tool(openai, name, name, args)).await;
                    let reply = read(&mut socket).await;
                    let result = if openai {
                        assert_eq!(reply["item"]["call_id"], name);
                        assert_eq!(read(&mut socket).await["type"], "response.create");
                        serde_json::from_str(reply["item"]["output"].as_str().unwrap()).unwrap()
                    } else {
                        let output = &reply["toolResponse"]["functionResponses"][0];
                        assert_eq!(output["name"], name);
                        output["response"].clone()
                    };
                    match name {
                        "find" => assert_eq!(result["matches"][0]["id"], "field"),
                        "check" => assert_eq!(result["enabled"], true),
                        "say" => assert_eq!(result["ok"], true),
                        "task" => assert_eq!(result, json!({"ok":true,"state":"planning","steps_reported":0,"last_step":null})),
                        _ => unreachable!(),
                    }
                }
                send(
                    &mut socket,
                    call(
                        openai,
                        "step-1",
                        "CLICK {\"element\":\"field\",\"intent\":\"Preview\"}\n",
                    ),
                )
                .await;
                let receipt = read(&mut socket).await;
                if openai {
                    assert_eq!(receipt["item"]["call_id"], "step-1");
                    assert!(
                        receipt["item"]["output"]
                            .as_str()
                            .unwrap()
                            .contains("applied")
                    );
                    assert!(read(&mut socket).await.to_string().contains("fresh"));
                    assert_eq!(read(&mut socket).await["type"], "response.create");
                } else {
                    let output = &receipt["toolResponse"]["functionResponses"][0];
                    assert_eq!(output["id"], "step-1");
                    assert_eq!(output["response"]["status"], "applied");
                    assert_eq!(output["response"]["observation"]["snapshot"], "fresh");
                }
                send(
                    &mut socket,
                    call(openai, "step-2", "DONE {\"intent\":\"Mock complete\"}\n"),
                )
                .await;
                let idle = read(&mut socket).await;
                if qwen {
                    assert_eq!(idle["audio"], "CQoAAA==");
                } else {
                    assert!(idle.to_string().contains("CQo="));
                }
                for _ in 0..24 {
                    send(&mut socket, if openai {
                        json!({"type":"response.output_audio.delta","delta":"BQYHCA=="})
                    } else {
                        json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm;rate=24000","data":"BQYHCA=="}}]}}})
                    }).await;
                }
                send(&mut socket, if openai {
                    json!({"type":"input_audio_buffer.speech_started"})
                } else {
                    json!({"serverContent":{"interrupted":true}})
                }).await;
            });

            let startup = Instant::now();
            let client = BrainClient::spawn_from(
                env!("CARGO_BIN_EXE_openskydive-brain").as_ref(),
                Settings {
                    provider,
                    endpoint,
                    model: "mock".into(),
                    share_image: true,
                    show_image: false,
                    language: Default::default(),
                },
            )
            .await
            .unwrap();
            let startup_ms = startup.elapsed().as_secs_f64() * 1000.0;
            let (request, mut observation) = fixture();
            observation.elements[0].label = "Send message".into();
            let mut run = Run::new(request);
            use openskydive_desktop::brain_link::LiveEvent;
            let stopped = Arc::new(AtomicBool::new(false));
            client.set_live_stop(stopped.clone()).unwrap();
            let mut events = client.live_events().unwrap();
            client.offer_live_screen("/9j/2Q==".into()).await.unwrap();
            client.offer_live_screen("/9j/2Q==".into()).await.unwrap();
            let planning_started = Instant::now();
            let (step, ()) = tokio::join!(run.next(&observation, &client, &stopped), async {
                planning.await.unwrap();
                client.offer_live_screen("/9gA/9k=".into()).await.unwrap();
                client.audio(&[1, 2, 3, 4]).await.unwrap();
                if qwen {
                    client.audio(&[5, 6]).await.unwrap();
                }
            });
            let mut received_audio = false;
            let mut received_notice = false;
            let mut received_transcript = false;
            for _ in 0..3 {
                match events.recv().await.unwrap() {
                    LiveEvent::Audio(pcm) => {
                        assert_eq!(pcm, [5, 6, 7, 8]);
                        received_audio = true;
                    }
                    LiveEvent::Notice(text) => {
                        assert_eq!(text, "Reading the current window");
                        received_notice = true;
                    }
                    LiveEvent::Transcript(text) => {
                        assert_eq!(text, "Click Send");
                        received_transcript = true;
                    }
                    LiveEvent::Interrupted => panic!("Unexpected interruption before proposal"),
                }
            }
            assert!(received_audio && received_notice && received_transcript);
            let Step::Proposal(pending) = step.unwrap() else {
                panic!("expected proposal");
            };
            let proposal_ms = planning_started.elapsed().as_secs_f64() * 1000.0;
            assert!(pending.proposal().needs_approval);
            assert_eq!(pending.proposal().action.intent(), "Activate Send message.");
            let id = pending.proposal().id.clone();
            let approved = pending.approve(&id, Instant::now()).unwrap();
            observation.snapshot = "fresh".into();
            assert_eq!(run.record(approved, &observation).unwrap(), Status::Applied);
            assert!(matches!(
                run.next(&observation, &client, &stopped).await.unwrap(),
                Step::Finished(Status::Done, _)
            ));
            client.audio(&[9, 10]).await.unwrap();
            if qwen {
                client.audio(&[0, 0, 0, 0]).await.unwrap();
            }
            loop {
                match events.recv().await {
                    Ok(LiveEvent::Interrupted) => break,
                    Ok(LiveEvent::Audio(_)) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    other => panic!("Expected interruption, got {} error", other.err().unwrap()),
                }
            }
            assert!(stopped.load(Ordering::SeqCst));
            server.await.unwrap();
            println!("{}", json!({
                "benchmark": "live-mock",
                "provider": name,
                "brain_spawn_handshake_ms": startup_ms,
                "live_request_to_gated_proposal_and_audio_ms": proposal_ms,
            }));
        })
        .await
        .unwrap();
    }
}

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
                "chat/completions",
                br#"{"choices":[{"message":{"content":"{\"for_me\":true,\"request_complete\":false}"}}]}"#.as_slice(),
                0,
            ),
            (
                "chat/completions",
                br#"{"choices":[{"message":{"content":"{\"for_me\":true,\"request_complete\":true}"}}]}"#.as_slice(),
                0,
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
                if path == "chat/completions" {
                    "POST /v1/chat/completions HTTP/1.1".into()
                } else {
                    format!("POST /v1/audio/{path} HTTP/1.1")
                }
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
            } else if path == "chat/completions" {
                let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(json["model"], "fixture");
                assert_eq!(json["response_format"]["type"], "json_object");
                assert!(json["messages"][1]["content"].as_str().unwrap().starts_with("type testing"));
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
            language: Default::default(),
        },
    )
    .await
    .unwrap();
    client.start_voice().await.unwrap();
    client.audio(&[1; 960]).await.unwrap();
    assert_eq!(client.transcript(false).await.unwrap(), "type testing");
    let unfinished = client
        .voice_request_decision("type testing and".into())
        .await
        .unwrap();
    assert!(unfinished.for_me && !unfinished.request_complete);
    let complete = client
        .voice_request_decision("type testing audio".into())
        .await
        .unwrap();
    assert!(complete.for_me && complete.request_complete);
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
            language: Default::default(),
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
            language: Default::default(),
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

#[tokio::test(flavor = "current_thread")]
async fn reusable_brain_authenticates_and_accepts_separate_sessions() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use std::{process::Stdio, time::Duration};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        process::Command,
        time::timeout,
    };
    use tokio_tungstenite::{connect_async, tungstenite::Message};
    use uuid::Uuid;

    timeout(Duration::from_secs(12), async {
        let client_nonce = Uuid::new_v4();
        let brain_nonce = Uuid::new_v4();
        let mut server = Command::new(env!("CARGO_BIN_EXE_openskydive-brain"))
            .arg("--serve").stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true)
            .spawn().unwrap();
        let mut stdin = server.stdin.take().unwrap();
        let config = json!({
            "settings":{"provider":"demo","endpoint":"","model":"","share_image":false},
            "client_nonce":client_nonce,"brain_nonce":brain_nonce,"listen_first":false
        });
        stdin.write_all(format!("{config}\n").as_bytes()).await.unwrap();
        drop(stdin);
        let port = BufReader::new(server.stdout.take().unwrap()).lines().next_line()
            .await.unwrap().unwrap().parse::<u16>().unwrap();
        let url = format!("ws://127.0.0.1:{port}/v1/session");

        let (mut rejected, _) = connect_async(&url).await.unwrap();
        let hello = json!({"type":"hello","version":1,"nonce":Uuid::new_v4()});
        rejected.send(Message::Text(hello.to_string().into())).await.unwrap();
        assert!(!matches!(rejected.next().await, Some(Ok(Message::Text(_)))));

        let (mut oversized, _) = connect_async(&url).await.unwrap();
        let mut oversized_hello = json!({"type":"hello","version":1,"nonce":client_nonce}).to_string();
        oversized_hello.push_str(&" ".repeat(8 * 1024 * 1024 + 1 - oversized_hello.len()));
        if oversized.send(Message::Text(oversized_hello.into())).await.is_ok() {
            assert!(!matches!(oversized.next().await, Some(Ok(Message::Text(_)))));
        }

        let (request, observation) = fixture();
        for _ in 0..2 {
            let (mut wire, _) = connect_async(&url).await.unwrap();
            let hello = json!({"type":"hello","version":1,"nonce":client_nonce});
            wire.send(Message::Text(hello.to_string().into())).await.unwrap();
            let response = wire.next().await.unwrap().unwrap();
            assert_eq!(serde_json::from_str::<Value>(response.to_text().unwrap()).unwrap(),
                json!({"type":"hello","version":1,"nonce":brain_nonce}));
            let observe = json!({"type":"observe","request":request,"observation":observation,"receipts":[]});
            wire.send(Message::Text(observe.to_string().into())).await.unwrap();
            let response = wire.next().await.unwrap().unwrap();
            let response: Value = serde_json::from_str(response.to_text().unwrap()).unwrap();
            assert_eq!(response["type"], "command");
            assert!(matches!(skydive_protocol::command::decode(response["line"].as_str().unwrap()).unwrap(),
                Action::TypeText { text, .. } if text == "hello"));
            wire.close(None).await.unwrap();
        }
    }).await.unwrap();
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
