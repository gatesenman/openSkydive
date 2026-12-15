use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub mod command;
pub mod media;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub for_me: bool,
    pub done: bool,
    pub risky: bool,
    pub stale: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Guide,
    DryRun,
    Background,
    Drive,
}

impl Mode {
    pub fn accepts_input(self) -> bool {
        matches!(self, Self::Background | Self::Drive)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Element { id: String },
    Visual { rect: Rect },
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Highlight {
        target: Target,
        intent: String,
    },
    TypeText {
        element: String,
        text: String,
        intent: String,
    },
    SetValue {
        element: String,
        text: String,
        intent: String,
    },
    Click {
        element: String,
        intent: String,
    },
    Invoke {
        element: String,
        intent: String,
    },
    DoubleClick {
        element: String,
        intent: String,
    },
    KeyChord {
        element: String,
        chord: Chord,
        intent: String,
    },
    Scroll {
        element: String,
        axis: ScrollAxis,
        steps: i8,
        intent: String,
    },
    Select {
        element: String,
        intent: String,
    },
    Expand {
        element: String,
        expanded: bool,
        intent: String,
    },
    FocusWindow {
        intent: String,
    },
    LaunchApp {
        app: LocalApp,
        intent: String,
    },
    Done {
        intent: String,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScrollAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LocalApp {
    Calculator,
    Notepad,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl Action {
    pub fn supports_background(&self) -> bool {
        match self {
            Self::Click { .. }
            | Self::Invoke { .. }
            | Self::TypeText { .. }
            | Self::SetValue { .. }
            | Self::Scroll { .. }
            | Self::Select { .. }
            | Self::Expand { .. }
            | Self::Highlight { .. }
            | Self::Done { .. } => true,
            Self::KeyChord { chord, .. } => {
                chord.ctrl && !chord.shift && !chord.alt && chord.key.eq_ignore_ascii_case("a")
            }
            Self::DoubleClick { .. } | Self::FocusWindow { .. } | Self::LaunchApp { .. } => false,
        }
    }

    pub fn element(&self) -> Option<&str> {
        match self {
            Self::Highlight {
                target: Target::Element { id },
                ..
            } => Some(id),
            Self::TypeText { element, .. }
            | Self::SetValue { element, .. }
            | Self::Click { element, .. }
            | Self::Invoke { element, .. }
            | Self::DoubleClick { element, .. }
            | Self::KeyChord { element, .. }
            | Self::Scroll { element, .. }
            | Self::Select { element, .. }
            | Self::Expand { element, .. } => Some(element),
            _ => None,
        }
    }

    pub fn intent(&self) -> &str {
        match self {
            Self::Highlight { intent, .. }
            | Self::TypeText { intent, .. }
            | Self::SetValue { intent, .. }
            | Self::Click { intent, .. }
            | Self::Invoke { intent, .. }
            | Self::DoubleClick { intent, .. }
            | Self::KeyChord { intent, .. }
            | Self::Scroll { intent, .. }
            | Self::Select { intent, .. }
            | Self::Expand { intent, .. }
            | Self::FocusWindow { intent }
            | Self::LaunchApp { intent, .. }
            | Self::Done { intent } => intent,
        }
    }
}

impl Chord {
    pub fn label(&self) -> String {
        format!(
            "{}{}{}{}",
            if self.ctrl { "Ctrl+" } else { "" },
            if self.alt { "Alt+" } else { "" },
            if self.shift { "Shift+" } else { "" },
            self.key
        )
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub id: String,
    pub parent: Option<String>,
    pub role: String,
    pub label: String,
    pub enabled: bool,
    pub editable: bool,
    pub rect: Rect,
    pub value: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub window: String,
    pub snapshot: String,
    pub width: u32,
    pub height: u32,
    pub elements: Vec<Element>,
    pub jpeg: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub mode: Mode,
    pub window: String,
    pub request: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub id: String,
    pub mode: Mode,
    pub window: String,
    pub snapshot: String,
    pub action: Action,
    pub rect: Rect,
    pub needs_approval: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Preview,
    Verified,
    Applied,
    Unverified,
    Denied,
    Stopped,
    Done,
    StepLimit,
}

#[derive(Clone, Debug, Serialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub proposal: Option<Proposal>,
    pub status: Status,
    pub step: usize,
    pub note: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_rejects_unknown_fields_and_verbs() {
        let valid =
            r#"{"kind":"type_text","element":"editor","text":"hello","intent":"Type hello"}"#;
        assert!(matches!(
            serde_json::from_str(valid),
            Ok(Action::TypeText { .. })
        ));
        let extra = valid.replace(r#""element""#, r#""auto_approve":true,"element""#);
        assert!(serde_json::from_str::<Action>(&extra).is_err());
        assert!(serde_json::from_str::<Action>(r#"{"kind":"shell","text":"hi"}"#).is_err());
    }

    #[test]
    fn drive_proposal_round_trips_with_chord_and_observation_identity() {
        let wire = serde_json::json!({
            "id": "approval", "mode": "drive", "window": "window", "snapshot": "frame",
            "action": {"kind": "key_chord", "element": "editor", "intent": "Select all",
                "chord": {"ctrl": true, "alt": false, "shift": false, "key": "a"}},
            "rect": {"x": 4, "y": 8, "width": 300, "height": 60},
            "needs_approval": true
        });
        let proposal: Proposal = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(proposal.snapshot, "frame");
        assert_eq!(proposal.action.element(), Some("editor"));
        assert_eq!(serde_json::to_value(proposal).unwrap(), wire);
    }

    #[test]
    fn observation_round_trips_with_parent_bounds_and_optional_media() {
        let wire = serde_json::json!({
            "window": "window", "snapshot": "frame", "width": 500, "height": 400,
            "elements": [
                {"id": "group", "parent": null, "role": "group", "label": "Settings",
                    "editable": false, "enabled": true, "value": null,
                    "rect": {"x": 5, "y": 5, "width": 200, "height": 60}},
                {"id": "edit", "parent": "group", "role": "edit", "label": "Editor",
                    "editable": true, "enabled": true, "value": "你好",
                    "rect": {"x": 6, "y": 6, "width": 150, "height": 20}}
            ],
            "jpeg": "AA=="
        });
        let frame: Observation = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(frame.elements[1].parent.as_deref(), Some("group"));
        assert_eq!(frame.elements[1].value.as_deref(), Some("你好"));
        assert_eq!(serde_json::to_value(frame).unwrap(), wire);
    }
}
