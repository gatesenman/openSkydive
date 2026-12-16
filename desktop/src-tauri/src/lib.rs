pub mod brain_link;
mod live;
pub mod model_catalog;
pub mod speech;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use skydive_brain::{Demo, HttpPlanner, Planner, Vendor};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Demo,
    OpenRouter,
    OpenAi,
    OpenAiResponses,
    Anthropic,
    Gemini,
    GeminiComputerUse,
    OpenAiRealtime,
    GeminiLive,
    QwenOmni,
    Ollama,
    Codex,
    Qwen,
    DeepSeek,
    Moonshot,
    Zhipu,
    SiliconFlow,
    Custom,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "ja")]
    Japanese,
    #[serde(rename = "ko")]
    Korean,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Chinese => "zh",
            Self::Japanese => "ja",
            Self::Korean => "ko",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Chinese => "Simplified Chinese",
            Self::Japanese => "Japanese",
            Self::Korean => "Korean",
        }
    }
}

impl Provider {
    pub fn is_live(self) -> bool {
        matches!(
            self,
            Self::OpenAiRealtime | Self::GeminiLive | Self::QwenOmni
        )
    }

    fn base(self) -> &'static str {
        match self {
            Self::OpenRouter => "https://openrouter.ai/api/v1/",
            Self::OpenAi | Self::OpenAiResponses | Self::OpenAiRealtime => {
                "https://api.openai.com/v1/"
            }
            Self::Anthropic => "https://api.anthropic.com/v1/",
            Self::Gemini | Self::GeminiComputerUse | Self::GeminiLive => {
                "https://generativelanguage.googleapis.com/v1beta/"
            }
            Self::Ollama => "http://127.0.0.1:11434/v1/",
            Self::Qwen | Self::QwenOmni => {
                "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/"
            }
            Self::DeepSeek => "https://api.deepseek.com/v1/",
            Self::Moonshot => "https://api.moonshot.cn/v1/",
            Self::Zhipu => "https://open.bigmodel.cn/api/paas/v4/",
            Self::SiliconFlow => "https://api.siliconflow.cn/v1/",
            Self::Demo | Self::Codex | Self::Custom => "",
        }
    }

    fn account(self) -> Option<&'static str> {
        Some(match self {
            Self::OpenRouter => "OPENROUTER_API_KEY",
            Self::OpenAi | Self::OpenAiResponses | Self::OpenAiRealtime => "OPENAI_API_KEY",
            Self::Anthropic => "ANTHROPIC_API_KEY",
            Self::Gemini | Self::GeminiComputerUse | Self::GeminiLive => "GEMINI_API_KEY",
            Self::Qwen | Self::QwenOmni => "DASHSCOPE_API_KEY",
            Self::DeepSeek => "DEEPSEEK_API_KEY",
            Self::Moonshot => "MOONSHOT_API_KEY",
            Self::Zhipu => "ZHIPU_API_KEY",
            Self::SiliconFlow => "SILICONFLOW_API_KEY",
            Self::Custom | Self::Demo | Self::Codex | Self::Ollama => return None,
        })
    }

    pub fn supports_speech(self) -> bool {
        matches!(self, Self::OpenAi | Self::Custom)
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
    #[serde(default)]
    pub language: Language,
}

impl Settings {
    fn base(&self) -> &str {
        if self.endpoint.trim().is_empty() {
            self.provider.base()
        } else {
            self.endpoint.trim()
        }
    }

    fn legacy_vendor(&self) -> Option<&'static str> {
        Some(match self.provider {
            Provider::OpenAi | Provider::Custom => "openai",
            Provider::OpenAiResponses => "openai-responses",
            Provider::Anthropic => "anthropic",
            Provider::Gemini => "gemini",
            Provider::GeminiComputerUse => "gemini-computer-use",
            Provider::OpenAiRealtime => "openai-realtime",
            Provider::GeminiLive => "gemini-live",
            Provider::QwenOmni => "qwen-omni",
            _ => return None,
        })
    }

    fn account_names(&self) -> Vec<String> {
        let endpoint = self.endpoint.trim();
        let mut accounts = Vec::new();
        if let Some(account) = self.provider.account() {
            if endpoint.is_empty()
                || (!self.provider.is_live()
                    && endpoint.trim_end_matches('/') == self.provider.base().trim_end_matches('/'))
            {
                accounts.push(account.to_string());
            }
        }
        if let Some(vendor) = self.legacy_vendor() {
            if !endpoint.is_empty() || self.provider != Provider::Custom {
                accounts.push(format!("{vendor}:{endpoint}"));
            }
        }
        accounts
    }

    pub fn save_key(&self, secret: &str) -> Result<()> {
        let accounts = self.account_names();
        let Some(account) = accounts.first() else {
            bail!("This provider does not use an API key")
        };
        if secret.is_empty() {
            for account in accounts {
                match keyring::Entry::new("openSkydive", &account)?.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        } else {
            keyring::Entry::new("openSkydive", account)?.set_password(secret)?;
        }
        Ok(())
    }

    pub fn has_key(&self) -> Result<bool> {
        Ok(self.key()?.is_some())
    }

    fn planner(&self) -> Result<Box<dyn Planner>> {
        let local_endpoint;
        let base = if self.provider == Provider::Ollama {
            local_endpoint = model_catalog::local_base(self.base())
                .map_err(|_| anyhow::anyhow!("Ollama requires a loopback URL"))?
                .join("v1/")?;
            local_endpoint.as_str()
        } else {
            self.base()
        };
        let vendor = match self.provider {
            Provider::Demo => return Ok(Box::new(Demo)),
            Provider::OpenAi
            | Provider::Custom
            | Provider::OpenRouter
            | Provider::Qwen
            | Provider::DeepSeek
            | Provider::Moonshot
            | Provider::Zhipu
            | Provider::SiliconFlow => Vendor::OpenAi,
            Provider::Ollama => Vendor::OpenAi,
            Provider::Codex => bail!("ChatGPT plan is not available on this desktop"),
            Provider::OpenAiResponses => Vendor::OpenAiResponses,
            Provider::Anthropic => Vendor::Anthropic,
            Provider::Gemini => Vendor::Gemini,
            Provider::GeminiComputerUse => Vendor::GeminiComputerUse,
            _ => anyhow::bail!("Live providers require a session"),
        };
        if self.provider == Provider::Custom && self.base().is_empty() {
            bail!("Enter a custom provider URL");
        }
        let key = self.key()?;
        Ok(Box::new(
            HttpPlanner::new(vendor, base, self.model.clone(), key.as_deref())?
                .with_reply_language(self.language.name()),
        ))
    }

    fn key(&self) -> Result<Option<String>> {
        for account in self.account_names() {
            match keyring::Entry::new("openSkydive", &account)?.get_password() {
                Ok(key) if !key.is_empty() => return Ok(Some(key)),
                Ok(_) | Err(keyring::Error::NoEntry) => {}
                Err(_) => bail!("Cannot read the OS keychain"),
            }
        }
        Ok(None)
    }
}
