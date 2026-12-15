#![cfg(windows)]

use skydive_brain::{Demo, Run, Step, plan};
use skydive_platform::{Native, Platform};
use skydive_protocol::{Mode, Request, Status};
use std::{sync::atomic::AtomicBool, time::Instant};

#[tokio::test]
#[ignore = "Requires an interactive session and a disposable Windows Notepad window"]
async fn notepad_modes() {
    let title = std::env::var("OPENSKYDIVE_E2E_TITLE").expect("Set OPENSKYDIVE_E2E_TITLE");
    let mut windows = Native
        .windows()
        .unwrap()
        .into_iter()
        .filter(|w| w.title == title);
    let target = windows.next().expect("Disposable Notepad window not found");
    assert!(windows.next().is_none(), "Ambiguous window title");
    let original = Native.observe(&target.id, true).unwrap();
    assert!(
        original
            .jpeg
            .as_ref()
            .is_some_and(|image| !image.is_empty())
    );
    let expected = "openSkydive Windows E2E";
    for mode in [Mode::Guide, Mode::DryRun, Mode::Drive] {
        let task = plan(
            Request {
                mode,
                window: target.id.clone(),
                request: format!("type {expected}"),
            },
            &original,
            &Demo,
        )
        .await
        .unwrap();
        let proposal = task.proposal();
        let id = proposal.id.clone();
        Native.screen_position(&target.id, proposal.rect).unwrap();
        if mode == Mode::Drive {
            let approval = task.authorize_automatic(&id, Instant::now()).unwrap();
            let stopped = AtomicBool::new(true);
            assert!(Native.apply(&approval, &original, &stopped).is_err());
            assert_eq!(
                Native.observe(&target.id, false).unwrap().elements,
                original.elements
            );
            let result = Native
                .apply(&approval, &original, &AtomicBool::new(false))
                .unwrap();
            assert_eq!(approval.verify(&result), Status::Verified);
        } else {
            assert!(!proposal.needs_approval);
            assert!(task.approve(&id, Instant::now()).is_err());
            assert_eq!(
                Native.observe(&target.id, false).unwrap().elements,
                original.elements
            );
        }
        println!("{mode:?}: OK");
    }
    let initial = Native.observe(&target.id, false).unwrap();
    let task = plan(
        Request {
            mode: Mode::Background,
            window: target.id,
            request: "type Background UI Automation E2E".into(),
        },
        &initial,
        &Demo,
    )
    .await
    .unwrap();
    let id = task.proposal().id.clone();
    let approval = task.approve(&id, Instant::now()).unwrap();
    use windows::Win32::{
        Foundation::POINT,
        UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow},
    };
    let mut before = POINT::default();
    let mut after = POINT::default();
    let foreground = unsafe { GetForegroundWindow() };
    unsafe { GetCursorPos(&mut before).unwrap() };
    let result = Native
        .apply(&approval, &initial, &AtomicBool::new(false))
        .unwrap();
    unsafe { GetCursorPos(&mut after).unwrap() };
    assert_eq!(unsafe { GetForegroundWindow() }, foreground);
    assert_eq!((after.x, after.y), (before.x, before.y));
    assert_eq!(approval.verify(&result), Status::Verified);
    println!(
        "Background: verified text via UI Automation without moving pointer or changing foreground"
    );
}

#[tokio::test]
#[ignore = "Requires interactive Calculator and a disposable Windows Notepad window"]
async fn calculator_and_notepad_multi_step() {
    let notepad = std::env::var("OPENSKYDIVE_E2E_TITLE").expect("Set OPENSKYDIVE_E2E_TITLE");
    let calculator =
        std::env::var("OPENSKYDIVE_E2E_CALCULATOR").expect("Set OPENSKYDIVE_E2E_CALCULATOR");
    for (title, request, count, completion) in [
        (calculator, "compute 12+30", 6, "Calculator displays 42."),
        (
            notepad,
            "type and select openSkydive multi-step",
            2,
            "Text entered and Select All applied.",
        ),
    ] {
        let mut matches = Native
            .windows()
            .unwrap()
            .into_iter()
            .filter(|w| w.title == title);
        let target = matches.next().expect("Expected test window");
        assert!(matches.next().is_none(), "Ambiguous test window title");
        let mut frame = Native.observe(&target.id, false).unwrap();
        let mut run = Run::new(Request {
            mode: Mode::Drive,
            window: target.id,
            request: request.into(),
        });
        let stopped = AtomicBool::new(false);
        let mut gate_ms = Vec::new();
        let mut execute_observe_ms = Vec::new();
        let mut next_frame_ms = Vec::new();
        loop {
            match run.next(&frame, &Demo, &stopped).await.unwrap() {
                Step::Proposal(pending) => {
                    let p = pending.proposal();
                    assert!(!p.needs_approval);
                    let id = p.id.clone();
                    let intent = p.action.intent().to_owned();
                    let gate_started = Instant::now();
                    let approval = pending.authorize_automatic(&id, gate_started).unwrap();
                    gate_ms.push(elapsed_ms(gate_started));
                    let execution_started = Instant::now();
                    let fresh = Native
                        .apply(&approval, &frame, &stopped)
                        .unwrap_or_else(|err| panic!("{title}: {intent}: {err}"));
                    execute_observe_ms.push(elapsed_ms(execution_started));
                    assert_ne!(fresh.snapshot, frame.snapshot);
                    let status = run.record(approval, &fresh).unwrap();
                    assert!(
                        matches!(status, Status::Applied | Status::Verified),
                        "{intent}: {status:?}"
                    );
                    let started = Instant::now();
                    let image = Native.capture_window(&fresh.window).unwrap();
                    assert!(!image.is_empty());
                    next_frame_ms.push(elapsed_ms(started));
                    println!("{title}: {intent} {status:?}");
                    frame = fresh;
                }
                Step::Finished(status, summary) => {
                    assert_eq!(status, Status::Done);
                    assert_eq!(run.completed(), count);
                    assert_eq!(summary.as_deref(), Some(completion));
                    println!("{title}: {count} steps. {completion}");
                    break;
                }
            }
        }
        summarize_latency(&title, "local_gate", &mut gate_ms);
        summarize_latency(
            &title,
            "native_execute_and_observe",
            &mut execute_observe_ms,
        );
        summarize_latency(&title, "capture_next_frame", &mut next_frame_ms);
        if request.starts_with("type ") {
            assert!(
                frame
                    .elements
                    .iter()
                    .any(|e| e.editable && e.value.as_deref() == Some("openSkydive multi-step"))
            );
        }
        if let Some(evidence) = std::env::var_os("OPENSKYDIVE_E2E_EVIDENCE") {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let file = if count == 6 {
                "script-calculator-42.jpg"
            } else {
                "script-notepad-select-all.jpg"
            };
            let jpeg = Native.observe(&frame.window, true).unwrap().jpeg.unwrap();
            let jpeg = STANDARD.decode(jpeg).unwrap();
            assert!(jpeg.starts_with(&[0xff, 0xd8]));
            let path = std::path::PathBuf::from(evidence).join(file);
            std::fs::write(&path, jpeg).unwrap();
            println!("Screenshot: {}", path.display());
        }
    }
}

fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.
}

fn summarize_latency(target: &str, stage: &str, durations: &mut [f64]) {
    durations.sort_by(f64::total_cmp);
    let percentile = |percent: usize| durations[(durations.len() * percent).div_ceil(100) - 1];
    println!(
        "{target}: {stage}_ms n={} p50={:.2} p95={:.2}",
        durations.len(),
        percentile(50),
        percentile(95)
    );
}
