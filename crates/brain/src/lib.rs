mod decisions;
pub use decisions::DecisionBackend;
mod planner;
pub use planner::{Candidate, Demo, HttpPlanner, Planner, Vendor};
pub mod pointer;
mod session;
pub use session::{MAX_STEPS, Receipt, Run, Step};

use anyhow::{Result, bail, ensure};
use skydive_protocol::*;
use std::time::{Duration, Instant};
use uuid::Uuid;

const APPROVAL_LIFETIME: Duration = Duration::from_secs(30);

pub struct Pending {
    proposal: Proposal,
    expires: Instant,
}

impl Pending {
    pub fn proposal(&self) -> &Proposal {
        &self.proposal
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.expires.saturating_duration_since(now)
    }

    pub fn approve(self, id: &str, now: Instant) -> Result<Approved> {
        ensure!(
            self.proposal.needs_approval,
            "Action does not require confirmation"
        );
        self.authorize(id, now)
    }

    pub fn authorize_automatic(self, id: &str, now: Instant) -> Result<Approved> {
        ensure!(
            self.proposal.mode == Mode::Drive && !self.proposal.needs_approval,
            "Action is not eligible for automatic Drive"
        );
        self.authorize(id, now)
    }

    fn authorize(self, id: &str, now: Instant) -> Result<Approved> {
        ensure!(
            self.proposal.id == id,
            "Approval does not match the proposal"
        );
        ensure!(
            now < self.expires,
            "Approval expired; request a new proposal"
        );
        ensure!(executable(&self.proposal), "Action is preview only");
        Ok(Approved(self.proposal))
    }
}

fn executable(proposal: &Proposal) -> bool {
    proposal.mode.accepts_input()
        && !matches!(
            proposal.action,
            Action::Highlight { .. } | Action::Done { .. }
        )
}

pub struct Approved(Proposal);

impl Approved {
    pub fn proposal(&self) -> &Proposal {
        &self.0
    }

    pub fn verify(self, observation: &Observation) -> Status {
        let p = self.0;
        if observation.window != p.window
            || observation.snapshot.is_empty()
            || observation.snapshot == p.snapshot
        {
            return Status::Unverified;
        }
        match p.action {
            Action::TypeText { element, text, .. } | Action::SetValue { element, text, .. } => {
                if unique_element(observation, &element)
                    .ok()
                    .and_then(|e| e.value.as_deref())
                    == Some(&text)
                {
                    Status::Verified
                } else {
                    Status::Unverified
                }
            }
            _ => Status::Applied,
        }
    }
}

pub async fn plan(
    request: Request,
    observation: &Observation,
    provider: &dyn Planner,
) -> Result<Pending> {
    let candidate = decide(&request, observation, provider, &[]).await?;
    prepare_candidate(request.mode, observation, candidate, Instant::now())
}

async fn decide(
    request: &Request,
    observation: &Observation,
    provider: &dyn Planner,
    history: &[crate::session::Receipt],
) -> Result<Candidate> {
    let decision = heuristic_decision(request, observation, None);
    ensure!(
        decision.for_me && !decision.stale,
        "Observation does not match the selected window"
    );
    ensure!(
        !request.request.trim().is_empty() && request.request.chars().count() <= 2000,
        "Enter a request of 1–2000 characters"
    );
    let mut candidate = if let Some(action) = instant(&request.request, observation)? {
        Candidate::local(if history.is_empty() {
            action
        } else {
            Action::Done {
                intent: "Local command complete.".into(),
            }
        })
    } else {
        provider.candidate(request, observation, history).await?
    };
    let mut local = heuristic_decision(request, observation, Some(&candidate.action));
    if let Some(decision) = candidate.decision {
        ensure!(
            decision.for_me,
            "The request does not apply to the selected window"
        );
        ensure!(!decision.stale, "The observation needs to be refreshed");
        ensure!(
            decision.done == local.done,
            "Provider decision contradicts its action"
        );
        local.risky |= decision.risky;
    }
    if local.stale
        && let Some(id) = candidate.action.element()
    {
        unique_element(observation, id)?;
    }
    candidate.decision = Some(local);
    Ok(candidate)
}

fn instant(request: &str, observation: &Observation) -> Result<Option<Action>> {
    Ok(match request.trim().to_ascii_lowercase().as_str() {
        "show editor" | "显示编辑器" | "エディターを表示" | "편집기 표시" => {
            Some(Action::Highlight {
                target: Target::Element {
                    id: editor(observation)?.id.clone(),
                },
                intent: "Use this editable field.".into(),
            })
        }
        "show window" | "显示窗口" | "ウィンドウを表示" | "창 표시" => {
            Some(Action::Highlight {
                target: Target::Visual {
                    rect: Rect {
                        x: 0,
                        y: 0,
                        width: observation.width,
                        height: observation.height,
                    },
                },
                intent: "This is the selected window.".into(),
            })
        }
        "focus window" | "聚焦窗口" | "ウィンドウにフォーカス" | "창에 포커스" => {
            Some(Action::FocusWindow {
                intent: String::new(),
            })
        }
        "select all" | "全选" | "すべて選択" | "모두 선택" => Some(Action::KeyChord {
            element: editor(observation)?.id.clone(),
            chord: Chord {
                ctrl: true,
                alt: false,
                shift: false,
                key: "a".into(),
            },
            intent: String::new(),
        }),
        "launch calculator" | "打开计算器" | "電卓を開く" | "계산기 열기" => {
            Some(Action::LaunchApp {
                app: LocalApp::Calculator,
                intent: String::new(),
            })
        }
        "launch notepad" | "打开记事本" | "メモ帳を開く" | "메모장 열기" => {
            Some(Action::LaunchApp {
                app: LocalApp::Notepad,
                intent: String::new(),
            })
        }
        _ => None,
    })
}

fn editor(observation: &Observation) -> Result<&Element> {
    let mut editors = observation.elements.iter().filter(|e| e.editable);
    let Some(editor) = editors.next() else {
        bail!("No editable field was found")
    };
    ensure!(
        editors.next().is_none(),
        "Multiple editable fields; target is ambiguous"
    );
    Ok(editor)
}

fn unique_element<'a>(observation: &'a Observation, id: &str) -> Result<&'a Element> {
    ensure!(!id.is_empty(), "Empty element identifier");
    let mut matches = observation.elements.iter().filter(|e| e.id == id);
    let Some(element) = matches.next() else {
        bail!("Element is missing from the observation")
    };
    ensure!(matches.next().is_none(), "Element identifier is ambiguous");
    Ok(element)
}

fn prepare(
    mode: Mode,
    observation: &Observation,
    mut action: Action,
    now: Instant,
) -> Result<Pending> {
    ensure!(
        mode != Mode::Background || action.supports_background(),
        "This action needs Drive; Background uses accessibility without injecting input"
    );
    let target = action
        .element()
        .map(|id| unique_element(observation, id))
        .transpose()?;
    if !matches!(action, Action::Highlight { .. }) {
        ensure!(target.is_none_or(|e| e.enabled), "Element is disabled");
    }
    let label = target
        .map(|e| e.label.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("the target");
    let frame = Rect {
        x: 0,
        y: 0,
        width: observation.width,
        height: observation.height,
    };
    let rect = match &mut action {
        Action::TypeText { text, intent, .. } | Action::SetValue { text, intent, .. } => {
            ensure!(
                !text.is_empty()
                    && text.chars().count() <= 2000
                    && !text.chars().any(char::is_control),
                "Only non-empty single-line text up to 2000 characters is supported"
            );
            let target = target.ok_or_else(|| anyhow::anyhow!("Missing text target"))?;
            ensure!(target.editable, "Element is not editable");
            *intent = format!("Replace text in {label}.");
            target.rect
        }
        Action::Highlight { target, intent } => {
            ensure!(
                !intent.trim().is_empty() && intent.chars().count() <= 500,
                "Invalid highlight instruction"
            );
            match target {
                Target::Element { id } => unique_element(observation, id)?.rect,
                Target::Visual { rect } => *rect,
            }
        }
        Action::Click { intent, .. } | Action::Invoke { intent, .. } => {
            *intent = format!("Activate {label}.");
            target.unwrap().rect
        }
        Action::DoubleClick { intent, .. } => {
            *intent = format!("Double-click {label}.");
            target.unwrap().rect
        }
        Action::KeyChord { chord, intent, .. } => {
            chord.key.make_ascii_lowercase();
            ensure!(valid_chord(chord), "Unsupported or system-wide key chord");
            *intent = format!("Press {} in {label}.", chord.label());
            target.unwrap().rect
        }
        Action::Scroll {
            axis,
            steps,
            intent,
            ..
        } => {
            ensure!(
                (-5..=5).contains(steps) && *steps != 0,
                "Scroll requires 1–5 steps"
            );
            *intent = format!("Scroll {label} ({axis:?}, {steps} steps).");
            target.unwrap().rect
        }
        Action::Select { intent, .. } => {
            *intent = format!("Select {label}.");
            target.unwrap().rect
        }
        Action::Expand {
            expanded, intent, ..
        } => {
            *intent = format!("{} {label}.", if *expanded { "Expand" } else { "Collapse" });
            target.unwrap().rect
        }
        Action::FocusWindow { intent } => {
            *intent = "Focus the selected window.".into();
            frame
        }
        Action::LaunchApp { app, intent } => {
            *intent = format!("Launch Windows {app:?}.");
            frame
        }
        Action::Done { .. } => bail!("Completion cannot be executed as an action"),
    };
    ensure!(
        rect.width > 0 && rect.height > 0,
        "Target has no visible bounds"
    );
    ensure!(
        rect.x
            .checked_add(rect.width)
            .is_some_and(|right| right <= observation.width)
            && rect
                .y
                .checked_add(rect.height)
                .is_some_and(|bottom| bottom <= observation.height),
        "Target is outside the selected window"
    );
    let needs_approval = !matches!(action, Action::Highlight { .. })
        && (mode == Mode::Background
            || (mode == Mode::Drive && !low_risk(&action, target, observation)));
    Ok(Pending {
        proposal: Proposal {
            id: Uuid::new_v4().to_string(),
            mode,
            window: observation.window.clone(),
            snapshot: observation.snapshot.clone(),
            action,
            rect,
            needs_approval,
        },
        expires: now + APPROVAL_LIFETIME,
    })
}

fn prepare_candidate(
    mode: Mode,
    observation: &Observation,
    candidate: Candidate,
    now: Instant,
) -> Result<Pending> {
    let mut pending = prepare(mode, observation, candidate.action, now)?;
    if executable(pending.proposal()) && candidate.decision.is_some_and(|decision| decision.risky) {
        pending.proposal.needs_approval = true;
    }
    Ok(pending)
}

fn heuristic_decision(
    request: &Request,
    observation: &Observation,
    action: Option<&Action>,
) -> Decision {
    Decision {
        for_me: !request.window.is_empty() && request.window == observation.window,
        done: matches!(action, Some(Action::Done { .. })),
        risky: action.is_some_and(|action| {
            !matches!(action, Action::Done { .. } | Action::Highlight { .. })
                && !low_risk(
                    action,
                    action
                        .element()
                        .and_then(|id| unique_element(observation, id).ok()),
                    observation,
                )
        }),
        stale: observation.snapshot.is_empty()
            || action
                .and_then(Action::element)
                .is_some_and(|id| unique_element(observation, id).is_err()),
    }
}

fn low_risk(action: &Action, target: Option<&Element>, observation: &Observation) -> bool {
    let mut ancestor = target;
    for depth in 0..=observation.elements.len() {
        let Some(element) = ancestor else { break };
        if depth == observation.elements.len() {
            return false;
        }
        if element
            .label
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| {
                matches!(
                    word.to_ascii_lowercase().as_str(),
                    "send"
                        | "submit"
                        | "delete"
                        | "remove"
                        | "purchase"
                        | "buy"
                        | "pay"
                        | "checkout"
                        | "confirm"
                        | "close"
                        | "password"
                        | "passcode"
                        | "publish"
                        | "discard"
                        | "erase"
                        | "transfer"
                )
            })
        {
            return false;
        }
        match element.parent.as_deref() {
            None => break,
            Some(id) => match unique_element(observation, id) {
                Ok(parent) => ancestor = Some(parent),
                Err(_) => return false,
            },
        }
    }
    let editor =
        target.is_some_and(|e| e.editable && matches!(e.role.as_str(), "edit" | "document"));
    match action {
        Action::TypeText { .. } | Action::SetValue { .. } => editor,
        Action::KeyChord { chord, .. } => {
            editor && chord.ctrl && !chord.alt && !chord.shift && chord.key == "a"
        }
        Action::Scroll { .. } | Action::Expand { .. } | Action::FocusWindow { .. } => true,
        Action::Click { .. } | Action::Invoke { .. } => target.is_some_and(|e| {
            e.role == "button"
                && matches!(
                    e.label.trim().to_ascii_lowercase().as_str(),
                    "0" | "1"
                        | "2"
                        | "3"
                        | "4"
                        | "5"
                        | "6"
                        | "7"
                        | "8"
                        | "9"
                        | "zero"
                        | "one"
                        | "two"
                        | "three"
                        | "four"
                        | "five"
                        | "six"
                        | "seven"
                        | "eight"
                        | "nine"
                        | "+"
                        | "-"
                        | "*"
                        | "/"
                        | "="
                        | "plus"
                        | "add"
                        | "minus"
                        | "subtract"
                        | "multiply"
                        | "divide"
                        | "equals"
                )
        }),
        _ => false,
    }
}

fn valid_chord(chord: &Chord) -> bool {
    let key = chord.key.as_str();
    if chord.alt {
        return !chord.ctrl
            && !chord.shift
            && (key == "f4" || (key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic()));
    }
    (key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric())
        || matches!(
            key,
            "enter"
                | "escape"
                | "tab"
                | "backspace"
                | "delete"
                | "left"
                | "right"
                | "up"
                | "down"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
                | "space"
                | "f2"
                | "f3"
                | "f4"
                | "f5"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation() -> Observation {
        Observation {
            window: "window".into(),
            snapshot: "frame1".into(),
            width: 500,
            height: 400,
            jpeg: None,
            elements: vec![Element {
                id: "editor".into(),
                parent: None,
                role: "edit".into(),
                label: "Notes".into(),
                enabled: true,
                editable: true,
                rect: Rect {
                    x: 4,
                    y: 6,
                    width: 88,
                    height: 24,
                },
                value: Some(String::new()),
            }],
        }
    }

    fn request(mode: Mode, text: &str) -> Request {
        Request {
            mode,
            window: "window".into(),
            request: text.into(),
        }
    }

    #[test]
    fn desktop_actions_gate_high_risk_labels_and_chords() {
        for label in ["Submit order", "Send message", "Delete file", "Purchase"] {
            let mut frame = observation();
            frame.elements[0].label = label.into();
            let p = prepare(
                Mode::Drive,
                &frame,
                Action::Click {
                    element: "editor".into(),
                    intent: "Open a preview".into(),
                },
                Instant::now(),
            )
            .unwrap();
            assert!(p.proposal().needs_approval);
            assert_eq!(p.proposal().action.intent(), format!("Activate {label}."));
        }
        for (ctrl, alt, key) in [(true, false, "W"), (false, true, "F4")] {
            let action = Action::KeyChord {
                element: "editor".into(),
                chord: Chord {
                    ctrl,
                    alt,
                    shift: false,
                    key: key.into(),
                },
                intent: String::new(),
            };
            for mode in [Mode::Drive, Mode::Guide, Mode::DryRun] {
                let pending =
                    prepare(mode, &observation(), action.clone(), Instant::now()).unwrap();
                assert_eq!(pending.proposal().needs_approval, mode == Mode::Drive);
            }
        }
    }

    #[test]
    fn background_requires_approval_and_rejects_actions_that_need_foreground_input() {
        for (input, allowed) in [
            (r#"{"kind":"invoke","element":"editor","intent":""}"#, true),
            (
                r#"{"kind":"key_chord","element":"editor","chord":{"ctrl":true,"alt":false,"shift":false,"key":"A"},"intent":""}"#,
                true,
            ),
            (
                r#"{"kind":"key_chord","element":"editor","chord":{"ctrl":true,"alt":false,"shift":false,"key":"w"},"intent":""}"#,
                false,
            ),
            (
                r#"{"kind":"launch_app","app":"calculator","intent":""}"#,
                false,
            ),
            (r#"{"kind":"focus_window","intent":""}"#, false),
            (
                r#"{"kind":"double_click","element":"editor","intent":""}"#,
                false,
            ),
        ] {
            let action = serde_json::from_str(input).unwrap();
            let step = prepare(Mode::Background, &observation(), action, Instant::now());
            if allowed {
                let pending = step.unwrap();
                assert!(pending.proposal().needs_approval);
                let id = pending.proposal().id.clone();
                assert!(pending.approve(&id, Instant::now()).is_ok());
            } else {
                assert!(step.is_err());
            }
        }
    }

    #[test]
    fn desktop_actions_reject_system_chords_invalid_scroll_and_unknown_targets() {
        for input in [
            r#"{"kind":"key_chord","element":"editor","chord":{"ctrl":true,"alt":true,"shift":false,"key":"delete"},"intent":""}"#,
            r#"{"kind":"scroll","element":"editor","axis":"vertical","steps":6,"intent":""}"#,
            r#"{"kind":"invoke","element":"old-id","intent":""}"#,
        ] {
            let action = serde_json::from_str(input).unwrap();
            assert!(prepare(Mode::Drive, &observation(), action, Instant::now()).is_err());
        }
        assert!(
            serde_json::from_str::<Action>(r#"{"kind":"launch_app","app":"cmd","intent":""}"#)
                .is_err()
        );
    }

    #[test]
    fn disabled_controls_can_be_highlighted_but_not_activated() {
        let mut frame = observation();
        frame.elements[0].enabled = false;
        let target = Target::Element {
            id: "editor".into(),
        };
        assert!(
            prepare(
                Mode::Drive,
                &frame,
                Action::Highlight {
                    target,
                    intent: "Unavailable editor".into()
                },
                Instant::now()
            )
            .is_ok()
        );
        assert!(
            prepare(
                Mode::Drive,
                &frame,
                Action::Invoke {
                    element: "editor".into(),
                    intent: String::new()
                },
                Instant::now()
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn session_replans_from_fresh_state_until_demo_finishes() {
        let mut run = Run::new(request(Mode::Drive, "type and select hello"));
        let mut frame = observation();
        let stopped = std::sync::atomic::AtomicBool::new(false);
        for (index, expected) in [Status::Verified, Status::Applied].into_iter().enumerate() {
            let Step::Proposal(pending) = run.next(&frame, &Demo, &stopped).await.unwrap() else {
                panic!("expected action")
            };
            assert!(run.next(&frame, &Demo, &stopped).await.is_err());
            let id = pending.proposal().id.clone();
            assert!(!pending.proposal().needs_approval);
            let approved = pending.authorize_automatic(&id, Instant::now()).unwrap();
            frame.snapshot = format!("after-{index}");
            frame.elements[0].value = Some("hello".into());
            assert_eq!(run.record(approved, &frame).unwrap(), expected);
        }
        assert!(matches!(
            run.next(&frame, &Demo, &stopped).await.unwrap(),
            Step::Finished(Status::Done, Some(_))
        ));
        assert_eq!(run.completed(), 2);
    }

    #[tokio::test]
    async fn session_stops_on_unverified_result_stop_signal_and_step_limit() {
        struct Repeater;
        #[async_trait::async_trait]
        impl Planner for Repeater {
            async fn plan(&self, _: &Request, frame: &Observation) -> Result<Action> {
                Ok(Action::Click {
                    element: frame.elements[0].id.clone(),
                    intent: String::new(),
                })
            }
        }
        let mut frame = observation();
        for stale in [true, false] {
            let stopped = std::sync::atomic::AtomicBool::new(false);
            let mut run = Run::new(request(Mode::Drive, "click"));
            for i in 0..if stale { 1 } else { MAX_STEPS } {
                let Step::Proposal(pending) = run.next(&frame, &Repeater, &stopped).await.unwrap()
                else {
                    panic!("expected action")
                };
                let id = pending.proposal().id.clone();
                let approved = pending.approve(&id, Instant::now()).unwrap();
                if !stale {
                    frame.snapshot = format!("step-{i}");
                }
                run.record(approved, &frame).unwrap();
            }
            let expected = if stale {
                Status::Unverified
            } else {
                Status::StepLimit
            };
            assert!(
                matches!(run.next(&frame, &Repeater, &stopped).await.unwrap(),
                Step::Finished(actual, None) if actual == expected)
            );
            stopped.store(true, std::sync::atomic::Ordering::SeqCst);
            assert!(matches!(
                run.next(&frame, &Repeater, &stopped).await.unwrap(),
                Step::Finished(Status::Stopped, None)
            ));
        }
    }

    #[tokio::test]
    async fn visual_modes_cannot_authorize_writes() {
        for mode in [Mode::Guide, Mode::DryRun] {
            let p = plan(request(mode, "type hello"), &observation(), &Demo)
                .await
                .unwrap();
            let id = p.proposal().id.clone();
            assert!(!p.proposal().needs_approval);
            assert!(p.approve(&id, Instant::now()).is_err());
        }
    }

    #[tokio::test]
    async fn drive_approval_is_bound_to_proposal_and_expires() {
        let mut frame = observation();
        frame.elements[0].label = "Password".into();
        let p = plan(request(Mode::Drive, "type hello"), &frame, &Demo)
            .await
            .unwrap();
        assert!(p.proposal().needs_approval);
        assert!(p.approve("other", Instant::now()).is_err());
        let p = plan(request(Mode::Drive, "type hello"), &frame, &Demo)
            .await
            .unwrap();
        let id = p.proposal().id.clone();
        assert_eq!(
            p.remaining(p.expires - Duration::from_secs(1)),
            Duration::from_secs(1)
        );
        assert_eq!(p.remaining(p.expires), Duration::ZERO);
        assert!(p.approve(&id, Instant::now() + APPROVAL_LIFETIME).is_err());
    }

    #[tokio::test]
    async fn automatic_authorization_rejects_wrong_ids_expired_risky_and_preview_steps() {
        let mut frame = observation();
        for (mode, label, input, wrong_id, expired) in [
            (Mode::Drive, "Notes", "type hello", true, false),
            (Mode::Drive, "Notes", "type hello", false, true),
            (Mode::Drive, "Submit order", "type hello", false, false),
            (Mode::Drive, "Notes", "show editor", false, false),
            (Mode::Background, "Notes", "type hello", false, false),
            (Mode::Guide, "Notes", "type hello", false, false),
            (Mode::DryRun, "Notes", "type hello", false, false),
        ] {
            frame.elements[0].label = label.into();
            let pending = plan(request(mode, input), &frame, &Demo).await.unwrap();
            let id = if wrong_id {
                "wrong".into()
            } else {
                pending.proposal().id.clone()
            };
            let now = if expired {
                Instant::now() + APPROVAL_LIFETIME
            } else {
                Instant::now()
            };
            assert!(
                pending.authorize_automatic(&id, now).is_err(),
                "{mode:?} {input}"
            );
        }
    }

    #[tokio::test]
    async fn checkpoint_reuses_completed_receipts_but_cannot_reuse_pending_input() {
        let mut run = Run::new(request(Mode::Drive, "type and select hello"));
        let stopped = std::sync::atomic::AtomicBool::new(false);
        let mut frame = observation();
        let before = run.checkpoint().unwrap();
        let Step::Proposal(step) = run.next(&frame, &Demo, &stopped).await.unwrap() else {
            panic!("Expected action")
        };
        assert!(run.checkpoint().is_none());
        let id = step.proposal().id.clone();
        let approved = step.authorize_automatic(&id, Instant::now()).unwrap();
        frame.snapshot = "fresh".into();
        frame.elements[0].value = Some("hello".into());
        assert_eq!(run.record(approved, &frame).unwrap(), Status::Verified);
        assert_eq!(run.checkpoint().unwrap().completed(), 1);
        let mut resumed = before;
        let Step::Proposal(fresh) = resumed.next(&frame, &Demo, &stopped).await.unwrap() else {
            panic!("Expected replanned action")
        };
        assert_ne!(fresh.proposal().id, id);
        assert_eq!(fresh.proposal().snapshot, "fresh");
    }

    #[tokio::test]
    async fn verification_checks_fresh_matching_native_state() {
        for (snapshot, value, expected) in [
            ("frame1", "hello", Status::Unverified),
            ("frame2", "wrong", Status::Unverified),
            ("frame2", "hello", Status::Verified),
        ] {
            let mut frame = observation();
            let p = plan(request(Mode::Drive, "type hello"), &frame, &Demo)
                .await
                .unwrap();
            let id = p.proposal().id.clone();
            let approved = p.authorize_automatic(&id, Instant::now()).unwrap();
            frame.snapshot = snapshot.into();
            frame.elements[0].value = Some(value.into());
            assert_eq!(approved.verify(&frame), expected);
        }
    }

    #[test]
    fn heuristic_classifies_offline_completion_risk_and_staleness() {
        let mut frame = observation();
        let request = request(Mode::Drive, "show window");
        let done = Action::Done {
            intent: "Complete".into(),
        };
        assert_eq!(
            heuristic_decision(&request, &frame, Some(&done)),
            Decision {
                for_me: true,
                done: true,
                risky: false,
                stale: false
            }
        );
        let missing = Action::Click {
            element: "missing".into(),
            intent: String::new(),
        };
        let decision = heuristic_decision(&request, &frame, Some(&missing));
        assert!(!decision.done && decision.risky && decision.stale);
        frame.window = "unrelated".into();
        assert!(!heuristic_decision(&request, &frame, None).for_me);
    }

    #[tokio::test]
    async fn provider_can_raise_risk_or_decline_but_not_remove_local_approval() {
        struct Advisory(Decision);
        #[async_trait::async_trait]
        impl Planner for Advisory {
            async fn plan(&self, _: &Request, _: &Observation) -> Result<Action> {
                Ok(Action::TypeText {
                    element: "editor".into(),
                    text: "hello".into(),
                    intent: String::new(),
                })
            }

            async fn candidate(
                &self,
                request: &Request,
                observation: &Observation,
                _: &[Receipt],
            ) -> Result<Candidate> {
                Ok(Candidate {
                    action: self.plan(request, observation).await?,
                    decision: Some(self.0),
                })
            }
        }
        let base = Decision {
            for_me: true,
            done: false,
            risky: true,
            stale: false,
        };
        let request = request(Mode::Drive, "mock");
        let mut frame = observation();
        let raised = plan(request.clone(), &frame, &Advisory(base))
            .await
            .unwrap();
        assert!(raised.proposal().needs_approval);
        frame.elements[0].label = "Password".into();
        let lowered = plan(
            request.clone(),
            &frame,
            &Advisory(Decision {
                risky: false,
                ..base
            }),
        )
        .await
        .unwrap();
        assert!(lowered.proposal().needs_approval);
        for decision in [
            Decision {
                for_me: false,
                ..base
            },
            Decision {
                stale: true,
                ..base
            },
            Decision { done: true, ..base },
        ] {
            assert!(
                plan(request.clone(), &frame, &Advisory(decision))
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn instant_highlight_does_not_call_model_or_require_approval() {
        struct Never;
        #[async_trait::async_trait]
        impl Planner for Never {
            async fn plan(&self, _: &Request, _: &Observation) -> Result<Action> {
                panic!("model called")
            }
        }
        let p = plan(request(Mode::Drive, "Show editor"), &observation(), &Never)
            .await
            .unwrap();
        assert!(matches!(p.proposal().action, Action::Highlight { .. }));
        assert!(!p.proposal().needs_approval);
    }

    #[test]
    fn rejects_uneditable_ambiguous_out_of_bounds_and_multiline_targets() {
        let command = |text: &str| Action::TypeText {
            element: "editor".into(),
            text: text.into(),
            intent: "model copy".into(),
        };
        let mut frame = observation();
        assert!(prepare(Mode::Drive, &frame, command("line\nbreak"), Instant::now()).is_err());
        frame.elements.push(frame.elements[0].clone());
        assert!(prepare(Mode::Guide, &frame, command("line"), Instant::now()).is_err());
        frame.elements.pop();
        frame.elements[0].editable = false;
        assert!(prepare(Mode::Drive, &frame, command("line"), Instant::now()).is_err());
        frame.elements[0].editable = true;
        frame.elements[0].rect.x = u32::MAX;
        assert!(prepare(Mode::DryRun, &frame, command("line"), Instant::now()).is_err());
    }

    #[test]
    fn only_launch_requires_confirmation_for_window_actions() {
        for action in [
            Action::FocusWindow {
                intent: String::new(),
            },
            Action::LaunchApp {
                app: LocalApp::Notepad,
                intent: String::new(),
            },
        ] {
            for mode in [Mode::Guide, Mode::DryRun, Mode::Drive] {
                let pending =
                    prepare(mode, &observation(), action.clone(), Instant::now()).unwrap();
                let id = pending.proposal().id.clone();
                let requires_confirmation = matches!(action, Action::LaunchApp { .. });
                assert_eq!(
                    pending.proposal().needs_approval,
                    mode == Mode::Drive && requires_confirmation
                );
                assert_eq!(
                    if requires_confirmation {
                        pending.approve(&id, Instant::now())
                    } else {
                        pending.authorize_automatic(&id, Instant::now())
                    }
                    .is_ok(),
                    mode == Mode::Drive
                );
            }
        }
    }

    #[tokio::test]
    async fn session_refuses_an_id_that_disappeared_between_steps() {
        struct OldId;
        #[async_trait::async_trait]
        impl Planner for OldId {
            async fn plan(&self, _: &Request, _: &Observation) -> Result<Action> {
                Ok(Action::Click {
                    element: "editor".into(),
                    intent: String::new(),
                })
            }
        }
        let mut frame = observation();
        let mut run = Run::new(request(Mode::Drive, "click again"));
        let stopped = std::sync::atomic::AtomicBool::new(false);
        let Step::Proposal(pending) = run.next(&frame, &OldId, &stopped).await.unwrap() else {
            panic!("expected initial proposal")
        };
        let id = pending.proposal().id.clone();
        let approved = pending.approve(&id, Instant::now()).unwrap();
        frame.elements[0].id = "replacement".into();
        frame.snapshot = "new-frame".into();
        assert_eq!(run.record(approved, &frame).unwrap(), Status::Applied);
        assert_eq!(
            run.next(&frame, &OldId, &stopped)
                .await
                .err()
                .unwrap()
                .to_string(),
            "Element is missing from the observation"
        );
        assert_eq!(run.completed(), 1);
    }

    #[test]
    fn instant_command_requires_an_exact_phrase_and_one_editor() {
        let mut frame = observation();
        assert!(instant("show editor and type", &frame).unwrap().is_none());
        assert!(matches!(
            instant("show window", &frame).unwrap(),
            Some(Action::Highlight {
                target: Target::Visual { .. },
                ..
            })
        ));
        assert!(
            matches!(instant("select all", &frame).unwrap(), Some(Action::KeyChord { chord, .. }) if chord.ctrl && chord.key == "a")
        );
        assert!(matches!(
            instant("LAUNCH CALCULATOR", &frame).unwrap(),
            Some(Action::LaunchApp {
                app: LocalApp::Calculator,
                ..
            })
        ));
        assert!(matches!(
            instant("  SHOW Editor  ", &frame).unwrap(),
            Some(Action::Highlight { target: Target::Element { id }, .. }) if id == "editor"
        ));
        let mut second = frame.elements[0].clone();
        second.id = "second".into();
        frame.elements.push(second);
        assert_eq!(
            instant("show editor", &frame).unwrap_err().to_string(),
            "Multiple editable fields; target is ambiguous"
        );
        frame.elements.clear();
        assert_eq!(
            instant("show editor", &frame).unwrap_err().to_string(),
            "No editable field was found"
        );
    }

    #[test]
    fn instant_commands_accept_all_supported_languages() {
        let frame = observation();
        for phrase in [
            "show editor",
            "显示编辑器",
            "エディターを表示",
            "편집기 표시",
        ] {
            assert!(matches!(
                instant(phrase, &frame).unwrap(),
                Some(Action::Highlight { .. })
            ));
        }
        for phrase in ["select all", "全选", "すべて選択", "모두 선택"] {
            assert!(matches!(
                instant(phrase, &frame).unwrap(),
                Some(Action::KeyChord { .. })
            ));
        }
    }

    #[tokio::test]
    async fn rejected_approval_terminates_the_run_without_a_receipt_or_replan() {
        struct Never;
        #[async_trait::async_trait]
        impl Planner for Never {
            async fn plan(&self, _: &Request, _: &Observation) -> Result<Action> {
                panic!("model called after denial")
            }
        }
        let request = request(Mode::Drive, "type hello");
        let mut run = Run::new(request.clone());
        let mut frame = observation();
        frame.elements[0].label = "Submit response".into();
        let stopped = std::sync::atomic::AtomicBool::new(false);
        let Step::Proposal(pending) = run.next(&frame, &Demo, &stopped).await.unwrap() else {
            panic!("expected approval")
        };
        let different = plan(request, &frame, &Demo).await.unwrap();
        assert!(run.deny(different).is_err());
        run.deny(pending).unwrap();
        assert!(matches!(
            run.next(&frame, &Never, &stopped).await.unwrap(),
            Step::Finished(Status::Denied, None)
        ));
        assert_eq!(run.completed(), 0);
    }

    #[tokio::test]
    async fn stop_requested_during_planning_suppresses_the_proposal() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct StopsDuringPlan<'a>(&'a AtomicBool);
        #[async_trait::async_trait]
        impl Planner for StopsDuringPlan<'_> {
            async fn plan(&self, _: &Request, _: &Observation) -> Result<Action> {
                self.0.store(true, Ordering::SeqCst);
                Ok(Action::Click {
                    element: "editor".into(),
                    intent: String::new(),
                })
            }
        }
        let stopped = AtomicBool::new(false);
        let mut run = Run::new(request(Mode::Drive, "click editor"));
        assert!(matches!(
            run.next(&observation(), &StopsDuringPlan(&stopped), &stopped)
                .await
                .unwrap(),
            Step::Finished(Status::Stopped, None)
        ));
        assert_eq!(run.completed(), 0);
    }
}
