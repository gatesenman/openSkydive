use crate::{Provider, Settings};
use reqwest::{Client, RequestBuilder, StatusCode, Url, header};
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, time::Duration};

const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_PAGES: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogError {
    InvalidUrl,
    MissingKey,
    Keychain,
    BadKey,
    Network,
    Unavailable,
    InvalidCatalog,
    ModelMissing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Compatible,
    Gemini,
    Anthropic,
    Ollama,
}

fn loopback(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

fn https_or_loopback(raw: &str) -> Result<Url, CatalogError> {
    let url = Url::parse(raw).map_err(|_| CatalogError::InvalidUrl)?;
    if (url.scheme() == "https" || (url.scheme() == "http" && loopback(&url)))
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
    {
        Ok(url)
    } else {
        Err(CatalogError::InvalidUrl)
    }
}

pub(crate) fn local_base(raw: &str) -> Result<Url, CatalogError> {
    let mut url = https_or_loopback(raw)?;
    if !loopback(&url) || !matches!(url.path().trim_end_matches('/'), "" | "/v1") {
        return Err(CatalogError::InvalidUrl);
    }
    url.set_path("/");
    Ok(url)
}

fn endpoint(settings: &Settings) -> Result<(Url, Format), CatalogError> {
    let provider = settings.provider;
    if matches!(provider, Provider::Demo | Provider::Codex)
        || (provider.is_live() && !settings.endpoint.trim().is_empty())
    {
        return Err(CatalogError::Unavailable);
    }
    if provider == Provider::Ollama {
        return Ok((
            local_base(settings.base())?
                .join("api/tags")
                .map_err(|_| CatalogError::InvalidUrl)?,
            Format::Ollama,
        ));
    }
    let format = match provider {
        Provider::Gemini | Provider::GeminiLive | Provider::GeminiComputerUse => Format::Gemini,
        Provider::Anthropic => Format::Anthropic,
        _ => Format::Compatible,
    };
    let mut url = https_or_loopback(settings.base())?;
    url.path_segments_mut()
        .map_err(|_| CatalogError::InvalidUrl)?
        .pop_if_empty()
        .push("models");
    Ok((url, format))
}

#[derive(Deserialize)]
struct Entry {
    #[serde(alias = "name")]
    id: String,
    #[serde(default, rename = "supportedGenerationMethods")]
    methods: Vec<String>,
}

#[derive(Deserialize)]
struct Page {
    #[serde(alias = "models")]
    data: Vec<Entry>,
    #[serde(default, rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    last_id: Option<String>,
}

impl Page {
    fn cursor(&self, format: Format) -> Result<Option<(&'static str, &str)>, CatalogError> {
        match format {
            Format::Gemini => Ok(self
                .next_page_token
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| ("pageToken", s))),
            Format::Anthropic if self.has_more => self
                .last_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| Some(("after_id", s)))
                .ok_or(CatalogError::InvalidCatalog),
            _ => Ok(None),
        }
    }
}

fn authorized(
    mut request: RequestBuilder,
    format: Format,
    key: Option<&str>,
) -> Result<RequestBuilder, CatalogError> {
    if format == Format::Anthropic {
        request = request.header("anthropic-version", "2023-06-01");
    }
    if let Some(key) = key {
        let (name, key) = match format {
            Format::Compatible => ("authorization", format!("Bearer {key}")),
            Format::Gemini => ("x-goog-api-key", key.to_owned()),
            Format::Anthropic => ("x-api-key", key.to_owned()),
            Format::Ollama => return Ok(request),
        };
        let mut value = header::HeaderValue::from_str(&key).map_err(|_| CatalogError::BadKey)?;
        value.set_sensitive(true);
        request = request.header(name, value);
    }
    Ok(request)
}

async fn fetch(
    url: Url,
    format: Format,
    provider: Provider,
    key: Option<&str>,
) -> Result<Vec<String>, CatalogError> {
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| CatalogError::Network)?;
    let mut request_url = url.clone();
    let mut models = Vec::new();
    for _ in 0..MAX_PAGES {
        let mut response = authorized(client.get(request_url.clone()), format, key)?
            .send()
            .await
            .map_err(|_| CatalogError::Network)?;
        let status = response.status();
        match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(CatalogError::BadKey),
            StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED => {
                return Err(CatalogError::Unavailable);
            }
            status
                if !status.is_success()
                    && !(status == StatusCode::BAD_REQUEST && format == Format::Gemini) =>
            {
                return Err(CatalogError::Network);
            }
            _ => {}
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| CatalogError::Network)? {
            if bytes.len() + chunk.len() > MAX_BODY {
                return Err(CatalogError::InvalidCatalog);
            }
            bytes.extend_from_slice(&chunk);
        }
        if status == StatusCode::BAD_REQUEST {
            let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
            if payload["error"]["details"]
                .as_array()
                .is_some_and(|details| {
                    details
                        .iter()
                        .any(|detail| detail["reason"] == "API_KEY_INVALID")
                })
            {
                return Err(CatalogError::BadKey);
            }
            return Err(CatalogError::Network);
        }
        let page: Page =
            serde_json::from_slice(&bytes).map_err(|_| CatalogError::InvalidCatalog)?;
        models.extend(page.data.iter().filter_map(|entry| {
            if format == Format::Gemini {
                let method = if provider == Provider::GeminiLive {
                    "bidiGenerateContent"
                } else {
                    "generateContent"
                };
                if !entry.methods.is_empty()
                    && !entry
                        .methods
                        .iter()
                        .any(|value| value.eq_ignore_ascii_case(method))
                {
                    return None;
                }
            }
            let id = if format == Format::Gemini {
                entry.id.strip_prefix("models/").unwrap_or(&entry.id)
            } else {
                &entry.id
            };
            (!id.is_empty()
                && id.len() <= 160
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/".contains(&byte)))
            .then(|| id.to_owned())
        }));
        if models.len() > 20_000 {
            return Err(CatalogError::InvalidCatalog);
        }
        let Some(cursor) = page.cursor(format)? else {
            models.sort_unstable();
            models.dedup();
            return Ok(models);
        };
        let mut next = url.clone();
        next.query_pairs_mut().append_pair(cursor.0, cursor.1);
        if next == request_url {
            return Err(CatalogError::InvalidCatalog);
        }
        request_url = next;
    }
    Err(CatalogError::InvalidCatalog)
}

pub async fn models(settings: Settings, test: bool) -> Result<Vec<String>, CatalogError> {
    let (url, format) = endpoint(&settings)?;
    let key_settings = settings.clone();
    let key = tokio::task::spawn_blocking(move || key_settings.key())
        .await
        .map_err(|_| CatalogError::Keychain)?
        .map_err(|_| CatalogError::Keychain)?;
    if key.is_none() && !loopback(&url) {
        return Err(CatalogError::MissingKey);
    }
    let models = tokio::time::timeout(
        Duration::from_secs(12),
        fetch(url, format, settings.provider, key.as_deref()),
    )
    .await
    .map_err(|_| CatalogError::Network)??;
    if test && !models.iter().any(|id| id == settings.model.trim()) {
        return Err(CatalogError::ModelMissing);
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    async fn fixture(
        replies: Vec<(&'static str, &'static str)>,
    ) -> (Url, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!(
            "http://{}/v1/models",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let handle = tokio::spawn(async move {
            let mut requests = Vec::new();
            for (status, body) in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                requests.push(request);
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(body.as_bytes()).await.unwrap();
            }
            requests
        });
        (url, handle)
    }

    #[tokio::test]
    async fn model_lists_use_provider_shapes_auth_and_pagination() {
        let cases = [
            (
                Format::Compatible,
                Provider::OpenAi,
                Some("test-key"),
                "authorization: Bearer test-key",
                vec![(
                    "200 OK",
                    r#"{"data":[{"id":"gpt-test"},{"id":"gpt-test"}]}"#,
                )],
                vec!["gpt-test"],
            ),
            (
                Format::Gemini,
                Provider::Gemini,
                Some("test-key"),
                "x-goog-api-key: test-key",
                vec![
                    (
                        "200 OK",
                        r#"{"models":[{"name":"models/embed","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"more"}"#,
                    ),
                    (
                        "200 OK",
                        r#"{"models":[{"name":"models/gemini-test","supportedGenerationMethods":["generateContent"]}]}"#,
                    ),
                ],
                vec!["gemini-test"],
            ),
            (
                Format::Anthropic,
                Provider::Anthropic,
                Some("test-key"),
                "x-api-key: test-key",
                vec![
                    (
                        "200 OK",
                        r#"{"data":[{"id":"claude-one"}],"has_more":true,"last_id":"claude-one"}"#,
                    ),
                    (
                        "200 OK",
                        r#"{"data":[{"id":"claude-two"}],"has_more":false}"#,
                    ),
                ],
                vec!["claude-one", "claude-two"],
            ),
            (
                Format::Ollama,
                Provider::Ollama,
                None,
                "",
                vec![("200 OK", r#"{"models":[{"name":"qwen2.5vl:7b"}]}"#)],
                vec!["qwen2.5vl:7b"],
            ),
        ];
        for (format, provider, key, header, replies, expected) in cases {
            let (url, server) = fixture(replies).await;
            assert_eq!(fetch(url, format, provider, key).await.unwrap(), expected);
            let requests = server.await.unwrap();
            assert!(requests[0].starts_with("GET /v1/models "));
            assert!(requests[0].contains(header));
            if format == Format::Ollama {
                assert!(!requests[0].contains("authorization"));
            }
            if format == Format::Gemini {
                assert!(requests[1].starts_with("GET /v1/models?pageToken=more "));
            }
            if format == Format::Anthropic {
                assert!(requests[0].contains("anthropic-version: 2023-06-01"));
                assert!(requests[1].starts_with("GET /v1/models?after_id=claude-one "));
            }
        }
    }

    #[tokio::test]
    async fn catalog_reports_bad_keys_malformed_lists_and_missing_models() {
        let (url, server) = fixture(vec![(
            "400 Bad Request",
            r#"{"error":{"details":[{"reason":"API_KEY_INVALID"}]}}"#,
        )])
        .await;
        assert_eq!(
            fetch(url, Format::Gemini, Provider::Gemini, Some("test-key")).await,
            Err(CatalogError::BadKey)
        );
        server.await.unwrap();
        let (url, server) = fixture(vec![("200 OK", "{}")]).await;
        assert_eq!(
            fetch(url, Format::Compatible, Provider::Custom, None).await,
            Err(CatalogError::InvalidCatalog)
        );
        server.await.unwrap();
        let (url, server) =
            fixture(vec![("200 OK", r#"{"models":[{"name":"present:7b"}]}"#)]).await;
        let settings = Settings {
            provider: Provider::Ollama,
            endpoint: url.join("/").unwrap().to_string(),
            model: "missing:7b".into(),
            share_image: false,
            show_image: false,
            language: Default::default(),
        };
        assert_eq!(
            models(settings, true).await,
            Err(CatalogError::ModelMissing)
        );
        assert!(server.await.unwrap()[0].starts_with("GET /api/tags "));
    }
}
