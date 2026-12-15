#![cfg(windows)]

use skydive_brain::{Demo, plan};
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
            let approval = task.approve(&id, Instant::now()).unwrap();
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
}
