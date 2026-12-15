use crate::Action;
use serde_json::Value;

const MAX_LINE_BYTES: usize = 16 * 1024;

pub fn encode(action: &Action) -> serde_json::Result<String> {
    let Value::Object(mut args) = serde_json::to_value(action)? else {
        return invalid("Command arguments must be an object");
    };
    let Some(Value::String(kind)) = args.remove("kind") else {
        return invalid("Missing command verb");
    };
    let line = format!(
        "{} {}\n",
        kind.to_ascii_uppercase(),
        serde_json::to_string(&args)?
    );
    if line.len() > MAX_LINE_BYTES {
        return invalid("Command exceeds size limit");
    }
    Ok(line)
}

pub fn decode(line: &str) -> serde_json::Result<Action> {
    if line.len() > MAX_LINE_BYTES {
        return invalid("Command exceeds size limit");
    }
    let Some(record) = line
        .strip_suffix('\n')
        .filter(|s| !s.contains(['\n', '\r']))
    else {
        return invalid("Expected one newline-terminated command");
    };
    let Some((verb, args)) = record.split_once(' ') else {
        return invalid("Expected a command verb and arguments");
    };
    if verb.is_empty() || !verb.bytes().all(|c| c.is_ascii_uppercase() || c == b'_') {
        return invalid("Invalid command verb");
    }
    let Some(args) = args.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return invalid("Command arguments must be an object");
    };
    let separator = if args.trim().is_empty() { "" } else { "," };
    serde_json::from_str(&format!(
        "{{\"kind\":\"{}\"{separator}{args}}}",
        verb.to_ascii_lowercase()
    ))
}

fn invalid<T>(message: &str) -> serde_json::Result<T> {
    Err(<serde_json::Error as serde::de::Error>::custom(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_round_trips_text_as_one_line() {
        let action = Action::TypeText {
            element: "editor".into(),
            text: "spaces, \"quotes\", and an escaped\nline".into(),
            intent: String::new(),
        };
        let line = encode(&action).unwrap();
        assert!(line.starts_with("TYPE_TEXT {"));
        assert_eq!(line.lines().count(), 1);
        assert_eq!(decode(&line).unwrap(), action);
    }

    #[test]
    fn rejects_partial_multiple_unknown_and_ambiguous_commands() {
        for line in [
            "DONE {\"intent\":\"partial\"}",
            "DONE {\"intent\":\"one\"}\nDONE {\"intent\":\"two\"}\n",
            "UNKNOWN {\"intent\":\"unknown\"}\n",
            "DONE {\"kind\":\"focus_window\",\"intent\":\"injected\"}\n",
            "DONE {\"intent\":\"one\",\"intent\":\"two\"}\n",
            "DONE {\"intent\":\"one\",\"unexpected\":true}\n",
            "DONE []\n",
            "DONE {}\n",
            "done {\"intent\":\"wrong case\"}\n",
        ] {
            assert!(decode(line).is_err(), "{line:?}");
        }
        let long = Action::Done {
            intent: "a".repeat(MAX_LINE_BYTES),
        };
        assert!(encode(&long).is_err());
        assert!(
            decode(&format!(
                "DONE {{\"intent\":\"{}\"}}\n",
                "a".repeat(MAX_LINE_BYTES)
            ))
            .is_err()
        );
    }
}
