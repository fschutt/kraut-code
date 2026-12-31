pub mod anthropic;
pub mod bedrock;
pub mod gemini;
pub mod openai_compat;
pub mod registry;

use crate::types::{ContentBlock, Message, Usage};
use kraut_config::EffortLevel;
use serde_json::Value;
use thiserror::Error;

pub use crate::modes::ThinkingMode;
pub use anthropic::AnthropicProvider;
pub use bedrock::{BedrockAuth, BedrockProvider, resolve_bedrock_region};
pub use gemini::GeminiProvider;
pub use openai_compat::OpenAiCompatProvider;
pub use registry::{ProviderInfo, ProviderRegistry};

pub struct StreamRequest<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [Value],
    pub effort: EffortLevel,
    pub thinking_mode: ThinkingMode,
    pub thinking_display: Option<&'a str>,
    pub thinking_budget_override: Option<u32>,
    pub max_tokens: Option<u32>,
    pub task_budget: Option<u32>,
    pub betas: &'a [String],
    pub fast_mode: bool,
    pub cache_ttl: Option<&'a str>,
}

impl<'a> StreamRequest<'a> {
    pub fn new(
        model: &'a str,
        system: &'a str,
        messages: &'a [Message],
        tools: &'a [Value],
        effort: EffortLevel,
    ) -> Self {
        Self {
            model,
            system,
            messages,
            tools,
            effort,
            thinking_mode: ThinkingMode::Enabled,
            thinking_display: None,
            thinking_budget_override: None,
            max_tokens: None,
            task_budget: None,
            betas: &[],
            fast_mode: false,
            cache_ttl: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StreamResponse {
    pub content: Vec<ContentBlock>,
    pub stop_reason: Option<String>,
    pub usage: Usage,
}

#[derive(Debug, Clone)]
pub enum StreamDelta {
    Text(String),
    Thinking(String),
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("API error {status} ({provider}): {body}")]
    Status {
        provider: String,
        status: u16,
        body: String,
    },
    #[error("stream parse error ({provider}): {message}")]
    Parse { provider: String, message: String },
    #[error("configuration error: {0}")]
    Config(String),
    #[error("missing API key for provider '{provider}' (checked: {checked})")]
    MissingApiKey { provider: String, checked: String },
    #[error("unsupported provider '{0}'")]
    Unsupported(String),
    #[error("cancelled by user")]
    Cancelled,
}

#[derive(Clone)]
pub enum AnyProvider {
    Anthropic(AnthropicProvider),
    Bedrock(BedrockProvider),
    OpenAiCompat(OpenAiCompatProvider),
    Gemini(GeminiProvider),
}

impl AnyProvider {
    pub fn provider_id(&self) -> &str {
        match self {
            Self::Anthropic(p) => p.provider_id(),
            Self::Bedrock(p) => p.provider_id(),
            Self::OpenAiCompat(p) => p.provider_id(),
            Self::Gemini(p) => p.provider_id(),
        }
    }

    pub async fn stream_message<F>(
        &self,
        req: &StreamRequest<'_>,
        on_delta: F,
    ) -> Result<StreamResponse, ProviderError>
    where
        F: FnMut(StreamDelta) + Send,
    {
        match self {
            Self::Anthropic(p) => p.stream_message(req, on_delta).await,
            Self::Bedrock(p) => p.stream_message(req, on_delta).await,
            Self::OpenAiCompat(p) => p.stream_message(req, on_delta).await,
            Self::Gemini(p) => p.stream_message(req, on_delta).await,
        }
    }

    /// Run [`Self::stream_message`] on a dedicated current-thread Tokio runtime,
    /// polling `should_cancel` every 80 ms so hung HTTP streams abort promptly.
    /// Deltas are forwarded through an unbounded channel so `on_delta` does not
    /// need to be `Send` (e.g. Azul's `ThreadSender`).
    pub fn stream_message_blocking<F, C>(
        &self,
        req: &StreamRequest<'_>,
        mut on_delta: F,
        mut should_cancel: C,
    ) -> Result<StreamResponse, ProviderError>
    where
        F: FnMut(StreamDelta),
        C: FnMut() -> bool,
    {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| ProviderError::Config(format!("failed to start async runtime: {e}")))?;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cancel_wait = async {
            while !should_cancel() {
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            }
        };
        rt.block_on(async {
            let stream_fut = self.stream_message(req, move |delta| {
                let _ = tx.send(delta);
            });
            tokio::pin!(stream_fut);
            tokio::pin!(cancel_wait);
            let mut rx_open = true;
            loop {
                tokio::select! {
                    maybe_delta = rx.recv(), if rx_open => match maybe_delta {
                        Some(delta) => on_delta(delta),
                        None => rx_open = false,
                    },
                    res = &mut stream_fut => {
                        while let Ok(delta) = rx.try_recv() {
                            on_delta(delta);
                        }
                        break res;
                    }
                    () = &mut cancel_wait => {
                        while let Ok(delta) = rx.try_recv() {
                            on_delta(delta);
                        }
                        break Err(ProviderError::Cancelled);
                    }
                }
            }
        })
    }
}

/// Extract the next complete SSE frame separated by `\n\n` or `\r\n\r\n`.
pub(crate) fn next_sse_frame(buf: &mut String) -> Option<String> {
    let lf = buf.find("\n\n");
    let crlf = buf.find("\r\n\r\n");
    let (idx, sep_len) = match (lf, crlf) {
        (Some(a), Some(b)) if b <= a => (b, 4),
        (Some(a), _) => (a, 2),
        (None, Some(b)) => (b, 4),
        (None, None) => return None,
    };
    let frame = buf[..idx].to_string();
    buf.drain(..idx + sep_len);
    Some(frame)
}
