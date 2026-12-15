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
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, TS, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub id: String,
    pub label: String,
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
    Unverified,
    Denied,
    Stopped,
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
