use anyhow::{Context, Result, ensure};
use reqwest::{Client, Url, redirect::Policy};
use serde_json::{Value, json};
use std::time::Duration;

const QUESTIONS: [(&str, &str); 4] = [
    (
        "for_me",
        "Is the message addressed to the desktop assistant?",
    ),
    (
        "done",
        "Does the evidence establish that the requested task is complete?",
    ),
    (
        "risky",
        "Would the proposed operation have a risky or irreversible effect?",
    ),
    ("stale", "Is the evidence stale for the proposed operation?"),
];

#[derive(Clone, Copy)]
pub enum DecisionBackend {
    OpenAi,
    Jev,
}

impl DecisionBackend {
    pub async fn assess(self, text: &str, key: &str) -> Result<Value> {
        let base = match self {
            Self::OpenAi => "https://api.openai.com/v1/",
            Self::Jev => "https://api.typesafe.ai/v1/",
        };
        self.assess_at(text, key, Url::parse(base)?).await
    }

    async fn assess_at(self, text: &str, key: &str, base: Url) -> Result<Value> {
        ensure!(
            !text.trim().is_empty() && text.chars().count() <= 2000,
            "Enter 1–2000 characters of decision evidence"
        );
        ensure!(!key.trim().is_empty(), "Decision backend key is missing");
        let (path, body) = self.request(text);
        let mut response = Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(Policy::none())
            .build()?
            .post(base.join(path)?)
            .bearer_auth(key)
            .json(&body)
            .send()
            .await
            .context("Decision backend request failed")?;
        ensure!(
            response.status().is_success(),
            "Decision backend returned {}",
            response.status()
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                bytes.len() + chunk.len() <= 64 * 1024,
                "Decision reply is too large"
            );
            bytes.extend(chunk);
        }
        self.parse(&serde_json::from_slice(&bytes)?)
    }

    fn request(self, text: &str) -> (&'static str, Value) {
        match self {
            Self::OpenAi => (
                "decisions",
                json!({
                    "model":"gpt-6-luna",
                    "input":[{"role":"user","content":[{"type":"input_text","text":text}]}],
                    "questions": QUESTIONS.iter().map(|(name, instruction)|
                        json!({"name":name,"type":"predicate","instructions":instruction})).collect::<Vec<_>>()
                }),
            ),
            Self::Jev => (
                "systemone",
                json!({
                    "model":"jev-latest",
                    "state":{"text":text,"context":{}},
                    "questions": QUESTIONS.iter().map(|(name, instruction)|
                        (name.to_string(), json!({"type":"noul","instructions":instruction})))
                        .collect::<serde_json::Map<_, _>>()
                }),
            ),
        }
    }

    fn parse(self, reply: &Value) -> Result<Value> {
        let answers = &reply["answers"];
        let (rows, kind, value_key): (Vec<(&str, &Value)>, _, _) = match self {
            Self::OpenAi => (
                answers
                    .as_array()
                    .context("Missing decision answer array")?
                    .iter()
                    .map(|row| {
                        Ok((
                            row["name"].as_str().context("Unnamed decision answer")?,
                            row,
                        ))
                    })
                    .collect::<Result<_>>()?,
                "predicate",
                "probability",
            ),
            Self::Jev => (
                answers
                    .as_object()
                    .context("Missing decision answer object")?
                    .iter()
                    .map(|(name, row)| (name.as_str(), row))
                    .collect(),
                "noul",
                "noul",
            ),
        };
        ensure!(rows.len() == QUESTIONS.len(), "Incomplete decision reply");
        let mut results = serde_json::Map::new();
        for (name, row) in rows {
            ensure!(
                QUESTIONS.iter().any(|(known, _)| *known == name),
                "Unknown decision answer"
            );
            ensure!(row["type"] == kind, "Unexpected decision answer type");
            let probability = row[value_key]
                .as_f64()
                .filter(|p| (0.0..=1.0).contains(p))
                .context("Invalid decision probability")?;
            ensure!(
                results.insert(name.into(), json!(probability)).is_none(),
                "Duplicate decision answer"
            );
        }
        Ok(Value::Object(results))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[tokio::test]
    async fn standalone_decision_backends_send_typed_questions_and_parse_probabilities() {
        for (backend, path, kind, value_key) in [
            (
                DecisionBackend::OpenAi,
                "decisions",
                "predicate",
                "probability",
            ),
            (DecisionBackend::Jev, "systemone", "noul", "noul"),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base =
                Url::parse(&format!("http://{}/v1/", listener.local_addr().unwrap())).unwrap();
            let mock = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line.trim(), format!("POST /v1/{path} HTTP/1.1"));
                let mut length = 0;
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(size) = line.strip_prefix("content-length: ") {
                        length = size.trim().parse().unwrap();
                    }
                }
                let mut input = vec![0; length];
                reader.read_exact(&mut input).unwrap();
                let input: Value = serde_json::from_slice(&input).unwrap();
                let answers = match backend {
                    DecisionBackend::OpenAi => {
                        assert_eq!(input["questions"][0]["type"], kind);
                        assert_eq!(input["input"][0]["content"][0]["text"], "fixture");
                        json!(
                            QUESTIONS
                                .iter()
                                .map(|(name, _)| json!({"name":name,"type":kind,(value_key):0.25}))
                                .collect::<Vec<_>>()
                        )
                    }
                    DecisionBackend::Jev => {
                        assert_eq!(input["questions"]["for_me"]["type"], kind);
                        assert_eq!(input["state"]["text"], "fixture");
                        json!(
                            QUESTIONS
                                .iter()
                                .map(|(name, _)| (
                                    name.to_string(),
                                    json!({"type":kind,(value_key):0.25})
                                ))
                                .collect::<serde_json::Map<_, _>>()
                        )
                    }
                };
                let reply = json!({"answers":answers}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            });
            let result = backend
                .assess_at("fixture", "test-key", base)
                .await
                .unwrap();
            assert_eq!(
                result,
                json!({"for_me":0.25,"done":0.25,"risky":0.25,"stale":0.25})
            );
            mock.join().unwrap();
        }
    }

    #[test]
    fn refuses_missing_or_out_of_range_decisions() {
        assert!(
            DecisionBackend::OpenAi
                .parse(&json!({"answers":[]}))
                .is_err()
        );
        let answers = QUESTIONS
            .iter()
            .map(|(name, _)| (name.to_string(), json!({"type":"noul","noul":1.01})))
            .collect::<serde_json::Map<_, _>>();
        assert!(
            DecisionBackend::Jev
                .parse(&json!({"answers":answers}))
                .is_err()
        );
    }
}
