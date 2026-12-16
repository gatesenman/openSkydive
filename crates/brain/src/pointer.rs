use crate::{Pending, prepare};
use anyhow::{Context, Result, ensure};
use skydive_protocol::{Action, Element, Mode, Observation, Target};
use std::time::Instant;

pub struct PointerMatch {
    pub snapshot: String,
    pub element: String,
}

pub trait PointerInference {
    fn infer(&self, label: &str, snapshot: &str, elements: &[Element]) -> Result<PointerMatch>;
}

pub fn point(
    label: &str,
    observation: &Observation,
    backend: Option<&dyn PointerInference>,
) -> Result<Pending> {
    let label = label.trim();
    ensure!(
        !label.is_empty() && label.chars().count() <= 200,
        "Enter a label of 1–200 characters"
    );
    ensure!(
        !observation.snapshot.is_empty() && !observation.window.is_empty(),
        "No selected-window snapshot"
    );
    let elements = observation
        .elements
        .iter()
        .cloned()
        .map(|mut element| {
            element.value = None;
            element
        })
        .collect::<Vec<_>>();
    let found = match backend {
        Some(backend) => backend.infer(label, &observation.snapshot, &elements)?,
        None => {
            let term = label.to_lowercase();
            let mut candidates = elements
                .iter()
                .filter(|element| element.label.trim().to_lowercase() == term);
            let element = candidates
                .next()
                .context("No accessible element has that exact label")?;
            ensure!(candidates.next().is_none(), "Accessible label is ambiguous");
            PointerMatch {
                snapshot: observation.snapshot.clone(),
                element: element.id.clone(),
            }
        }
    };
    ensure!(
        found.snapshot == observation.snapshot,
        "Pointer result belongs to a stale snapshot"
    );
    prepare(
        Mode::Guide,
        observation,
        Action::Highlight {
            target: Target::Element { id: found.element },
            intent: "Point to the matched control.".into(),
        },
        Instant::now(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use skydive_protocol::Rect;

    #[test]
    fn pointer_is_a_read_only_highlight_and_refuses_ambiguous_or_stale_results() {
        let mut observation = Observation {
            window: "window".into(),
            snapshot: "fresh".into(),
            width: 30,
            height: 30,
            jpeg: None,
            elements: vec![Element {
                id: "a".into(),
                parent: None,
                role: "edit".into(),
                label: "Editor".into(),
                enabled: true,
                editable: true,
                value: Some("redact me".into()),
                rect: Rect {
                    x: 1,
                    y: 1,
                    width: 12,
                    height: 10,
                },
            }],
        };
        struct Fixture;
        impl PointerInference for Fixture {
            fn infer(&self, _: &str, _: &str, elements: &[Element]) -> Result<PointerMatch> {
                assert!(elements[0].value.is_none());
                Ok(PointerMatch {
                    snapshot: "previous".into(),
                    element: "a".into(),
                })
            }
        }
        let result = point(" editor ", &observation, None).unwrap();
        assert_eq!(result.proposal().mode, Mode::Guide);
        assert!(matches!(result.proposal().action, Action::Highlight { .. }));
        assert_eq!(result.proposal().rect, observation.elements[0].rect);
        assert!(point("Editor", &observation, Some(&Fixture)).is_err());
        observation.elements.push(observation.elements[0].clone());
        assert!(point("Editor", &observation, None).is_err());
    }
}
