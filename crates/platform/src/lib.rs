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

pub trait Platform {
    fn windows(&self) -> Result<Vec<Window>>;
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

pub fn require_drive(approval: &Approved, initial: &Observation) -> Result<()> {
    let proposal = approval.proposal();
    if proposal.mode != skydive_protocol::Mode::Drive
        || !proposal.needs_approval
        || proposal.window != initial.window
        || proposal.snapshot != initial.snapshot
    {
        bail!("Approval is not bound to this Drive observation");
    }
    Ok(())
}
