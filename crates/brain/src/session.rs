use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_STEPS: usize = 8;

pub enum Step {
    Proposal(Pending),
    Finished(Status, Option<String>),
}

#[derive(Clone)]
pub struct Receipt {
    pub intent: String,
    pub status: Status,
}

#[derive(Clone)]
pub struct Run {
    request: Request,
    history: Vec<Receipt>,
    last_status: Option<Status>,
    awaiting: Option<Proposal>,
}

impl Run {
    pub fn new(request: Request) -> Self {
        Self {
            request,
            history: Vec::new(),
            last_status: None,
            awaiting: None,
        }
    }

    pub fn completed(&self) -> usize {
        self.history.len()
    }

    pub fn request(&self) -> &Request {
        &self.request
    }

    pub fn checkpoint(&self) -> Option<Self> {
        (self.awaiting.is_none()
            && self
                .last_status
                .is_none_or(|status| matches!(status, Status::Applied | Status::Verified))
            && self.completed() < MAX_STEPS)
            .then(|| self.clone())
    }

    pub fn require_confirmation(&mut self, pending: &mut Pending) -> Result<()> {
        ensure!(
            self.awaiting.as_ref() == Some(pending.proposal()),
            "Confirmation policy does not match the pending step"
        );
        pending.proposal.needs_approval = true;
        self.awaiting = Some(pending.proposal().clone());
        Ok(())
    }

    pub async fn next(
        &mut self,
        observation: &Observation,
        planner: &dyn Planner,
        stopped: &AtomicBool,
    ) -> Result<Step> {
        if stopped.load(Ordering::SeqCst) {
            return Ok(Step::Finished(Status::Stopped, None));
        }
        ensure!(
            self.awaiting.is_none(),
            "Awaiting the current step's result"
        );
        if let Some(status) = self.last_status
            && !matches!(status, Status::Applied | Status::Verified)
        {
            return Ok(Step::Finished(status, None));
        }
        if self.completed() >= MAX_STEPS {
            return Ok(Step::Finished(Status::StepLimit, None));
        }
        let candidate = decide(&self.request, observation, planner, &self.history).await?;
        if stopped.load(Ordering::SeqCst) {
            return Ok(Step::Finished(Status::Stopped, None));
        }
        if let Action::Done { intent } = candidate.action {
            ensure!(
                !intent.trim().is_empty() && intent.chars().count() <= 500,
                "Invalid completion summary"
            );
            return Ok(Step::Finished(Status::Done, Some(intent)));
        }
        let pending = prepare_candidate(self.request.mode, observation, candidate, Instant::now())?;
        if executable(pending.proposal()) {
            self.awaiting = Some(pending.proposal().clone());
        }
        Ok(Step::Proposal(pending))
    }

    pub fn record(&mut self, approved: Approved, observed: &Observation) -> Result<Status> {
        let pending = self
            .awaiting
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No step awaiting verification"))?;
        ensure!(
            approved.proposal() == pending,
            "Result does not match the pending step"
        );
        let intent = pending.action.intent().to_owned();
        let status = approved.verify(observed);
        self.awaiting = None;
        self.last_status = Some(status);
        self.history.push(Receipt { intent, status });
        Ok(status)
    }

    pub fn deny(&mut self, pending: Pending) -> Result<()> {
        ensure!(
            pending.proposal().needs_approval && self.awaiting.as_ref() == Some(pending.proposal()),
            "Denial does not match the pending step"
        );
        self.awaiting = None;
        self.last_status = Some(Status::Denied);
        Ok(())
    }
}
