use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Guide,
    DryRun,
    Drive,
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
}
