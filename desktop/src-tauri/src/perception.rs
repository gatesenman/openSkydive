use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct Perception {
    session: Mutex<(u64, Option<Watch>)>,
    capturing: AtomicBool,
}

struct Watch {
    target: String,
    latest: Option<String>,
}

struct CaptureSlot<'a>(&'a AtomicBool);

impl Drop for CaptureSlot<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Perception {
    pub fn start(&self, target: String) -> u64 {
        let mut session = self.session.lock().unwrap();
        session.0 += 1;
        session.1 = Some(Watch {
            target,
            latest: None,
        });
        session.0
    }

    pub fn stop(&self, generation: Option<u64>) {
        let mut session = self.session.lock().unwrap();
        if generation.is_none_or(|id| id == session.0) {
            session.1 = None;
        }
    }

    pub fn sample(
        &self,
        generation: u64,
        capture: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Option<String>, String> {
        if self.capturing.swap(true, Ordering::Acquire) {
            return Ok(None);
        }
        let _slot = CaptureSlot(&self.capturing);
        let target = {
            let session = self.session.lock().unwrap();
            match session.1.as_ref() {
                Some(watch) if generation == session.0 => watch.target.clone(),
                _ => return Err("Live capture stopped".into()),
            }
        };
        let frame = capture(&target);
        let mut session = self.session.lock().unwrap();
        if generation != session.0 {
            return Err("Live capture stopped".into());
        }
        let watch = session.1.as_mut().ok_or("Live capture stopped")?;
        let frame = frame?;
        if watch.latest.as_ref() == Some(&frame) {
            return Ok(None);
        }
        watch.latest = Some(frame.clone());
        Ok(Some(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_frames_are_not_delivered_and_stale_stop_does_not_end_new_session() {
        let state = Perception::default();
        let first = state.start("Notepad".into());
        assert_eq!(
            state.sample(first, |_| Ok("A".into())).unwrap(),
            Some("A".into())
        );
        assert_eq!(state.sample(first, |_| Ok("A".into())).unwrap(), None);
        assert_eq!(
            state.sample(first, |_| Ok("B".into())).unwrap(),
            Some("B".into())
        );
        let second = state.start("Calculator".into());
        state.stop(Some(first));
        assert_eq!(
            state.sample(second, |target| Ok(target.into())).unwrap(),
            Some("Calculator".into())
        );
    }

    #[test]
    fn a_pending_frame_cannot_outlive_consent_and_second_capture_does_not_queue() {
        let state = Perception::default();
        let id = state.start("Notepad".into());
        let result = state.sample(id, |_| {
            assert_eq!(
                state.sample(id, |_| panic!("No second capture")).unwrap(),
                None
            );
            state.stop(None);
            Ok("private frame".into())
        });
        assert!(result.is_err());
        assert!(state.sample(id, |_| panic!("No consent")).is_err());
    }
}
