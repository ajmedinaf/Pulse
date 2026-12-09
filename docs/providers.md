# Hosted provider profiles

Run `pulse providers` to print the built-in endpoints and expected key names. Profiles
select an endpoint and credential variable for Pulse's existing Chat Completions SSE
transport. They do not install a client, select a model, retry failed calls or switch
providers. Ollama and custom OpenAI-compatible servers continue to work via `--backend`.

Hosted requests may incur API fees. Set the key in your
environment. A default benchmark schedules 20 measured requests plus two warm-ups. For
a small first call, specify your own model, disable warm-up and limit
both requests and output:

```sh
pulse MODEL_ID --provider groq -n 1 -c 1 --warmup 0 --max-tokens 16
```

`pulse models --provider groq` and `pulse doctor --provider groq` only issue a model-list
GET. A successful GET does not validate inference or model access. If model discovery
is unavailable, obtain the model ID from the provider. `--api-key-env NAME` overrides
the default variable without putting the secret on the command line.

Use `--provider` with the quick command, `bench`, `sweep` and `capacity`. In a study
TOML use `provider = "groq"` under `[backend]` instead of `kind`. A named profile
accepts a custom endpoint only on loopback with an explicit credential variable for
local tests. For another service, deployment or regional endpoint, use
`--backend openai --endpoint URL --api-key-env NAME`.

Named profiles omit `stream_options` by default so an endpoint need not support usage
opt-in. Use `--include-usage true` where supported; Pulse does not estimate missing
token counts. This transport expects text deltas and a `[DONE]` marker. Models that
require a different API, reject `max_tokens` or `temperature`, or require extra
parameters may not work. The Anthropic profile is the OpenAI compatibility endpoint,
not native Messages. Gemini uses the Gemini Developer API, not Vertex AI.

## Profile reference

| Profile | Key variable | HTTP chat endpoint | Provider documentation |
| --- | --- | --- | --- |
| `openai` | `OPENAI_API_KEY` | `https://api.openai.com/v1/chat/completions` | [API](https://developers.openai.com/api/reference/resources/chat) |
| `openrouter` | `OPENROUTER_API_KEY` | `https://openrouter.ai/api/v1/chat/completions` | [API](https://openrouter.ai/docs/api/reference/streaming) |
| `groq` | `GROQ_API_KEY` | `https://api.groq.com/openai/v1/chat/completions` | [API](https://console.groq.com/docs/openai) |
| `deepseek` | `DEEPSEEK_API_KEY` | `https://api.deepseek.com/v1/chat/completions` | [API](https://api-docs.deepseek.com/) |
| `mistral` | `MISTRAL_API_KEY` | `https://api.mistral.ai/v1/chat/completions` | [API](https://docs.mistral.ai/api/) |
| `xai` | `XAI_API_KEY` | `https://api.x.ai/v1/chat/completions` | [API](https://docs.x.ai/docs/api-reference) |
| `together` | `TOGETHER_API_KEY` | `https://api.together.ai/v1/chat/completions` | [API](https://docs.together.ai/reference/chat-completions) |
| `fireworks` | `FIREWORKS_API_KEY` | `https://api.fireworks.ai/inference/v1/chat/completions` | [API](https://docs.fireworks.ai/api-reference/post-chatcompletions) |
| `cerebras` | `CEREBRAS_API_KEY` | `https://api.cerebras.ai/v1/chat/completions` | [API](https://inference-docs.cerebras.ai/api-reference/chat-completions) |
| `gemini` | `GEMINI_API_KEY` | `https://generativelanguage.googleapis.com/v1beta/openai/chat/completions` | [API](https://ai.google.dev/gemini-api/docs/openai) |
| `huggingface` | `HF_TOKEN` | `https://router.huggingface.co/v1/chat/completions` | [API](https://huggingface.co/docs/inference-providers/en/tasks/chat-completion) |
| `sambanova` | `SAMBANOVA_API_KEY` | `https://api.sambanova.ai/v1/chat/completions` | [API](https://docs.sambanova.ai/cloud/docs/get-started/openai-compatibility) |
| `moonshot` | `MOONSHOT_API_KEY` | `https://api.moonshot.ai/v1/chat/completions` | [API](https://platform.moonshot.ai/docs/api/chat) |
| `dashscope` | `DASHSCOPE_API_KEY` | `https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions` | [API](https://www.alibabacloud.com/help/en/model-studio/compatibility-of-openai-with-dashscope) |
| `siliconflow` | `SILICONFLOW_API_KEY` | `https://api.siliconflow.com/v1/chat/completions` | [API](https://docs.siliconflow.com/en/api-reference/chat-completions/chat-completions) |
| `nvidia` | `NVIDIA_API_KEY` | `https://integrate.api.nvidia.com/v1/chat/completions` | [API](https://docs.nvidia.com/nemo-helix/documentation/models-and-inference/) |
| `cohere` | `COHERE_API_KEY` | `https://api.cohere.ai/compatibility/v1/chat/completions` | [API](https://docs.cohere.com/docs/compatibility-api) |
| `inception` | `INCEPTION_API_KEY` | `https://api.inceptionlabs.ai/v1/chat/completions` | [API](https://docs.inceptionlabs.ai/elevenlabs-agent) |
| `venice` | `VENICE_API_KEY` | `https://api.venice.ai/api/v1/chat/completions` | [API](https://docs.venice.ai/api-reference/endpoint/chat/completions) |
| `zai` | `ZAI_API_KEY` | `https://api.z.ai/api/paas/v4/chat/completions` | [API](https://docs.z.ai/api-reference/llm/chat-completion) |
| `anthropic-compat` | `ANTHROPIC_API_KEY` | `https://api.anthropic.com/v1/chat/completions` | [API](https://platform.claude.com/docs/en/api/openai-sdk) |
