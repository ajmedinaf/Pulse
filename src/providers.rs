use clap::ValueEnum;
use serde::Deserialize;

/// Named presets for the OpenAI Chat Completions wire format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    Openai,
    Openrouter,
    Groq,
    Deepseek,
    Mistral,
    Xai,
    Together,
    Fireworks,
    Cerebras,
    Gemini,
    Huggingface,
    Sambanova,
    Moonshot,
    Dashscope,
    Siliconflow,
    Nvidia,
    Cohere,
    Inception,
    Venice,
    Zai,
    AnthropicCompat,
}

#[derive(Clone, Copy)]
pub struct Profile {
    pub chat: &'static str,
    pub models: Option<&'static str>,
    pub key_env: &'static str,
}

impl Provider {
    pub fn profile(self) -> Profile {
        macro_rules! profile {
            ($root:literal, $key:literal) => {
                Profile {
                    chat: concat!("https://", $root, "/chat/completions"),
                    models: Some(concat!("https://", $root, "/models")),
                    key_env: $key,
                }
            };
            ($root:literal, $key:literal, no_list) => {
                Profile {
                    models: None,
                    ..profile!($root, $key)
                }
            };
        }
        match self {
            Self::Openai => profile!("api.openai.com/v1", "OPENAI_API_KEY"),
            Self::Openrouter => profile!("openrouter.ai/api/v1", "OPENROUTER_API_KEY"),
            Self::Groq => profile!("api.groq.com/openai/v1", "GROQ_API_KEY"),
            Self::Deepseek => profile!("api.deepseek.com/v1", "DEEPSEEK_API_KEY"),
            Self::Mistral => profile!("api.mistral.ai/v1", "MISTRAL_API_KEY"),
            Self::Xai => profile!("api.x.ai/v1", "XAI_API_KEY"),
            Self::Together => profile!("api.together.ai/v1", "TOGETHER_API_KEY"),
            Self::Fireworks => profile!("api.fireworks.ai/inference/v1", "FIREWORKS_API_KEY"),
            Self::Cerebras => profile!("api.cerebras.ai/v1", "CEREBRAS_API_KEY"),
            Self::Gemini => profile!(
                "generativelanguage.googleapis.com/v1beta/openai",
                "GEMINI_API_KEY"
            ),
            Self::Huggingface => profile!("router.huggingface.co/v1", "HF_TOKEN"),
            Self::Sambanova => profile!("api.sambanova.ai/v1", "SAMBANOVA_API_KEY"),
            Self::Moonshot => profile!("api.moonshot.ai/v1", "MOONSHOT_API_KEY"),
            Self::Dashscope => profile!(
                "dashscope-intl.aliyuncs.com/compatible-mode/v1",
                "DASHSCOPE_API_KEY",
                no_list
            ),
            Self::Siliconflow => profile!("api.siliconflow.com/v1", "SILICONFLOW_API_KEY"),
            Self::Nvidia => profile!("integrate.api.nvidia.com/v1", "NVIDIA_API_KEY"),
            Self::Cohere => profile!("api.cohere.ai/compatibility/v1", "COHERE_API_KEY", no_list),
            Self::Inception => profile!("api.inceptionlabs.ai/v1", "INCEPTION_API_KEY", no_list),
            Self::Venice => profile!("api.venice.ai/api/v1", "VENICE_API_KEY"),
            Self::Zai => profile!("api.z.ai/api/paas/v4", "ZAI_API_KEY", no_list),
            Self::AnthropicCompat => profile!("api.anthropic.com/v1", "ANTHROPIC_API_KEY", no_list),
        }
    }

    pub fn id(self) -> String {
        self.to_possible_value()
            .expect("public provider")
            .get_name()
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn registry_targets_are_unique_https_and_documented() {
        let docs = include_str!("../docs/providers.md");
        let mut endpoints = BTreeSet::new();
        for provider in Provider::value_variants() {
            let profile = provider.profile();
            let url = reqwest::Url::parse(profile.chat).unwrap();
            assert!(endpoints.insert(url.clone()));
            assert_eq!(url.scheme(), "https");
            assert!(url.path().ends_with("/chat/completions"));
            assert!(url.username().is_empty() && url.password().is_none());
            assert!(url.query().is_none() && url.fragment().is_none());
            if let Some(models) = profile.models {
                let models = reqwest::Url::parse(models).unwrap();
                assert_eq!(url.origin(), models.origin());
                assert!(models.path().ends_with("/models"));
            }
            assert!(docs.contains(&format!(
                "| `{}` | `{}` | `{}` |",
                provider.id(),
                profile.key_env,
                profile.chat
            )));
        }
    }
}
