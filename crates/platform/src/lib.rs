use anyhow::{Result, bail};
use serde::Serialize;
use skydive_brain::Approved;
use skydive_protocol::{Observation, Rect};
use std::sync::atomic::AtomicBool;

#[derive(Debug, Serialize)]
pub struct Window {
    pub id: String,
    pub title: String,
}

#[derive(Serialize)]
pub struct Inspection {
    window: String,
    snapshot: String,
    width: u32,
    height: u32,
    elements: Vec<InspectedElement>,
}

#[derive(Serialize)]
struct InspectedElement {
    id: String,
    parent: Option<String>,
    role: String,
    label: String,
    enabled: bool,
    editable: bool,
    rect: Rect,
}

impl From<Observation> for Inspection {
    fn from(observation: Observation) -> Self {
        Self {
            window: observation.window,
            snapshot: observation.snapshot,
            width: observation.width,
            height: observation.height,
            elements: observation
                .elements
                .into_iter()
                .map(|element| InspectedElement {
                    id: element.id,
                    parent: element.parent,
                    role: element.role,
                    label: element.label,
                    enabled: element.enabled,
                    editable: element.editable,
                    rect: element.rect,
                })
                .collect(),
        }
    }
}

pub trait Platform {
    fn windows(&self) -> Result<Vec<Window>>;
    fn application_id(&self, _: &str) -> Result<String> {
        bail!("Native application identity is not implemented on this platform")
    }
    fn capture_window(&self, _: &str) -> Result<String> {
        bail!("Live capture is not implemented on this platform")
    }
    fn observe(&self, window: &str, image: bool) -> Result<Observation>;
    fn apply(
        &self,
        approval: &Approved,
        initial: &Observation,
        stopped: &AtomicBool,
    ) -> Result<Observation>;
    fn screen_position(&self, window: &str, rect: Rect) -> Result<(i32, i32)>;
}

pub struct Native;

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
impl Platform for Native {
    fn windows(&self) -> Result<Vec<Window>> {
        bail!("Native window observation is not implemented on this platform")
    }
    fn observe(&self, _: &str, _: bool) -> Result<Observation> {
        bail!("Native window observation is not implemented on this platform")
    }
    fn apply(&self, _: &Approved, _: &Observation, _: &AtomicBool) -> Result<Observation> {
        bail!("Native input is not implemented on this platform")
    }
    fn screen_position(&self, _: &str, _: Rect) -> Result<(i32, i32)> {
        bail!("Window position is not available on this platform")
    }
}

pub fn require_input_approval(approval: &Approved, initial: &Observation) -> Result<()> {
    let proposal = approval.proposal();
    if !proposal.mode.accepts_input()
        || proposal.window != initial.window
        || proposal.snapshot != initial.snapshot
    {
        bail!("Approval is not bound to this observation");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use skydive_brain::{Demo, plan};
    use skydive_protocol::{Element, Mode, Request};
    use std::time::Instant;

    #[tokio::test]
    async fn native_gate_rejects_approval_on_a_different_frame_or_window() {
        let initial = Observation {
            window: "target".into(),
            snapshot: "approved-frame".into(),
            width: 100,
            height: 100,
            jpeg: None,
            elements: vec![Element {
                id: "editor".into(),
                parent: None,
                role: "edit".into(),
                label: "Editor".into(),
                enabled: true,
                editable: true,
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: 20,
                    height: 20,
                },
                value: None,
            }],
        };
        let pending = plan(
            Request {
                mode: Mode::Drive,
                window: initial.window.clone(),
                request: "type hello".into(),
            },
            &initial,
            &Demo,
        )
        .await
        .unwrap();
        let id = pending.proposal().id.clone();
        let approval = pending.authorize_automatic(&id, Instant::now()).unwrap();

        assert!(require_input_approval(&approval, &initial).is_ok());
        let mut later = initial.clone();
        later.snapshot = "later-frame".into();
        assert!(require_input_approval(&approval, &later).is_err());
        let mut unrelated = initial;
        unrelated.window = "other-window".into();
        assert!(require_input_approval(&approval, &unrelated).is_err());
    }
}
