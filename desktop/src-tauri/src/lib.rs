pub mod brain_link;
mod live;
pub mod speech;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use skydive_brain::{Demo, HttpPlanner, Planner, Vendor};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Demo,
    OpenAi,
    OpenAiResponses,
    Anthropic,
    Gemini,
    GeminiComputerUse,
    OpenAiRealtime,
    GeminiLive,
    QwenOmni,
}

impl Provider {
    pub fn is_live(self) -> bool {
        matches!(
            self,
            Self::OpenAiRealtime | Self::GeminiLive | Self::QwenOmni
        )
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Settings {
    pub provider: Provider,
    pub endpoint: String,
    pub model: String,
    pub share_image: bool,
    #[serde(default)]
    pub show_image: bool,
}

impl Settings {
    pub fn entry(&self) -> Result<keyring::Entry> {
        let vendor = match self.provider {
            Provider::Demo => anyhow::bail!("Demo does not use a key"),
            Provider::OpenAi => "openai",
            Provider::OpenAiResponses => "openai-responses",
            Provider::Anthropic => "anthropic",
            Provider::Gemini => "gemini",
            Provider::GeminiComputerUse => "gemini-computer-use",
            Provider::OpenAiRealtime => "openai-realtime",
            Provider::GeminiLive => "gemini-live",
            Provider::QwenOmni => "qwen-omni",
        };
        Ok(keyring::Entry::new(
            "openSkydive",
            &format!("{vendor}:{}", self.endpoint.trim()),
        )?)
    }

    fn planner(&self) -> Result<Box<dyn Planner>> {
        let vendor = match self.provider {
            Provider::Demo => return Ok(Box::new(Demo)),
            Provider::OpenAi => Vendor::OpenAi,
            Provider::OpenAiResponses => Vendor::OpenAiResponses,
            Provider::Anthropic => Vendor::Anthropic,
            Provider::Gemini => Vendor::Gemini,
            Provider::GeminiComputerUse => Vendor::GeminiComputerUse,
            _ => anyhow::bail!("Live providers require a session"),
        };
        let key = self.key()?;
        Ok(Box::new(HttpPlanner::new(
            vendor,
            &self.endpoint,
            self.model.clone(),
            key.as_deref(),
        )?))
    }

    fn key(&self) -> Result<Option<String>> {
        match self.entry()?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => anyhow::bail!("Cannot read the OS keychain"),
        }
    }
}
