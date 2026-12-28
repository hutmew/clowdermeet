//! Claude by Anthropic, through the crate of the provider.

use anthropic::error::{ApiErrorKind, ErrorCode};
use anthropic::types::beta::AnthropicBeta;
use anthropic::types::beta::messages::{
    BetaEffortLevel, BetaFallbacksParam, BetaJsonOutputFormat, BetaMessage, BetaMessageParam,
    BetaOutputConfig, BetaStopReason, BetaUsage, MessageCountTokensParams, MessageCreateParams,
};
use anthropic::{Client, Error};
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use serde_json::Value;

use super::{
    MAX_TOKENS, NOT_THE_FORM, PATIENCE, Provider, Question, Said, SummaryFailure, Tokens,
    note_answer,
};
use crate::transcripts::asking::{MAX_ANSWER, ServiceFailure, note};
use crate::transcripts::settings::{SummarySettings, is_here};

const SERVICE: &str = "anthropic";
/// Somebody can set a limit of spending for an account. The API has no code for it when it is reached. It is a 400 like
/// every mistake of ours, and its page names these words, with which the message begins.
const OWN_LIMIT: &str = "You have reached your specified";
/// The crate would tell the provider with each request what kind of machine this is.
const OF_THIS_MACHINE: [&str; 4] = [
    "x-stainless-os",
    "x-stainless-arch",
    "x-stainless-runtime",
    "x-stainless-runtime-version",
];

pub struct Claude {
    client: Client,
    model: String,
}

fn tokens_of(usage: &BetaUsage) -> Tokens {
    let number = |tokens: Option<i64>| tokens.and_then(|n| u64::try_from(n).ok()).unwrap_or(0);
    let attempts = usage.iterations.iter().flatten().map(|attempt| Tokens {
        read: number(attempt.input_tokens())
            + number(attempt.cache_creation_input_tokens())
            + number(attempt.cache_read_input_tokens()),
        written: number(attempt.output_tokens()),
    });
    let sum = |a: Tokens, b: Tokens| Tokens {
        read: a.read + b.read,
        written: a.written + b.written,
    };
    // The numbers beside them are those of the last attempt alone.
    attempts.reduce(sum).unwrap_or_else(|| Tokens {
        read: number(Some(usage.input_tokens))
            + number(usage.cache_creation_input_tokens)
            + number(usage.cache_read_input_tokens),
        written: number(Some(usage.output_tokens)),
    })
}

impl Claude {
    pub fn new(settings: &SummarySettings) -> anyhow::Result<Self> {
        let client = Client::builder()
            .api_key(settings.key.expose())
            .base_url(&settings.url)
            // The worker counts each request and does all waiting.
            .max_retries(0)
            // Whoever sends us to another address would get the key there, and what people have said.
            .max_redirects(0)
            .max_response_bytes(MAX_ANSWER)
            .max_event_bytes(MAX_ANSWER)
            // This begins anew with everything that comes. `Writer` looks at the whole.
            .timeout(PATIENCE);
        let client = OF_THIS_MACHINE
            .into_iter()
            .fold(client, |client, name| client.remove_default_header(name));
        let client = match is_here(&settings.url) {
            true => client.no_proxy(),
            false => client,
        };
        Ok(Self {
            client: client.build()?,
            model: settings.model.clone(),
        })
    }

    /// The part that is counted.
    fn request(&self, question: &Question, max_tokens: u32) -> MessageCreateParams {
        let text = BetaMessageParam::user(&*question.text);
        let output = BetaOutputConfig::new()
            .effort(BetaEffortLevel::Medium)
            .format(BetaJsonOutputFormat::new(question.schema.clone()));
        MessageCreateParams::new(&*self.model, [text], i64::from(max_tokens))
            .system(question.system)
            .output_config(output)
    }

    async fn counted(&self, question: &Question) -> Result<u64, ServiceFailure> {
        let request = self.request(question, MAX_TOKENS[0]);
        let request = MessageCountTokensParams::from(&request);
        let answer = self.client.beta().messages().count_tokens(request).await;
        let tokens = answer.map_err(|error| failure(&error.into()))?.input_tokens;
        tokens.try_into().map_err(|_| {
            let said = format!("the service has counted {tokens} tokens");
            ServiceFailure::unanswered(SERVICE, said, false, false)
        })
    }

    async fn answer(
        &self,
        question: &Question,
        max_tokens: u32,
    ) -> (Result<Said, SummaryFailure>, Option<Tokens>) {
        // If the model declines, another one answers in the same call. The provider decides which one.
        let request = self
            .request(question, max_tokens)
            .add_beta(AnthropicBeta::ServerSideFallback2026_07_01)
            .fallbacks(BetaFallbacksParam::Default);
        let messages = self.client.beta().messages();
        let answer = async {
            let stream = messages.create_stream(request).accumulate().await?;
            Ok::<_, Error>(stream.final_message().await?)
        };
        match answer.await {
            Ok(message) => {
                let tokens = Some(tokens_of(&message.usage));
                let stop_reason = message.stop_reason.as_ref().map(BetaStopReason::as_str);
                note_answer(SERVICE, stop_reason, tokens);
                (said(&message), tokens)
            }
            // What had come until then says less than what is billed.
            Err(error) => (Err(failure(&error).into()), None),
        }
    }
}

/// Only what the model has ended by itself counts, whatever the rest looks like.
fn said(message: &BetaMessage) -> Result<Said, SummaryFailure> {
    match &message.stop_reason {
        Some(BetaStopReason::EndTurn) => match message.parse_output::<Value>() {
            Ok(json) => Ok(Said {
                json,
                model: message.model.as_str().to_owned(),
            }),
            // The error would show what the model has written.
            Err(_) => Err(NOT_THE_FORM),
        },
        Some(BetaStopReason::MaxTokens) => Err(SummaryFailure::TooShort),
        Some(BetaStopReason::Refusal) => Err(SummaryFailure::Declined),
        Some(BetaStopReason::SchemaEnforcementFailed) => {
            Err(SummaryFailure::Unusable("schema_enforcement_failed"))
        }
        _ => Err(SummaryFailure::Unusable("another stop reason")),
    }
}

fn failure(error: &Error) -> ServiceFailure {
    let said = error.to_string();
    match error {
        Error::Api(error) => {
            let status = match error.status() {
                status if status.is_success() => status_of(error.kind()),
                status => status.as_u16(),
            };
            let code = error.error_code();
            let kind = code.map(ErrorCode::as_str);
            let kind = kind.or(error.error_type().map(|kind| kind.as_str()));
            note(SERVICE, status, kind, error.request_id());
            let is_own_limit = status == 400
                && error
                    .message()
                    .is_some_and(|said| said.starts_with(OWN_LIMIT));
            let used_up = is_own_limit || code.is_some_and(says_used_up);
            ServiceFailure::of(status, said, error.retry_after(), used_up)
        }
        // It has begun with its answer, so it has worked on it, whatever it says now.
        Error::Event(error) => {
            let status = status_of(error.kind());
            let kind = error.error_type().map(|kind| kind.as_str());
            note(SERVICE, status, kind, error.request_id());
            let used_up = error.error_code().is_some_and(says_used_up);
            match ServiceFailure::of(status, said, error.retry_after(), used_up) {
                ServiceFailure::Busy { said, after } => ServiceFailure::Later {
                    said,
                    after,
                    timed_out: false,
                },
                failure => failure,
            }
        }
        // It would not even send it, or it was sent to another address.
        Error::Request(_) => ServiceFailure::Refused(said),
        Error::Timeout(error) => {
            ServiceFailure::unanswered(SERVICE, said, error.is_connect(), true)
        }
        Error::Connection(error) => {
            ServiceFailure::unanswered(SERVICE, said, error.is_connect(), false)
        }
        _ => ServiceFailure::unanswered(SERVICE, said, false, false),
    }
}

fn says_used_up(code: &ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::EnforcedSpendLimitReached | ErrorCode::ContractSpendLimitReached
    )
}

/// An error can stand in an answer that began well.
fn status_of(kind: ApiErrorKind) -> u16 {
    match kind {
        ApiErrorKind::BadRequest => 400,
        ApiErrorKind::Authentication => 401,
        ApiErrorKind::PaymentRequired => 402,
        ApiErrorKind::PermissionDenied => 403,
        ApiErrorKind::NotFound => 404,
        ApiErrorKind::ContentTooLarge => 413,
        ApiErrorKind::RateLimit => 429,
        _ => 500,
    }
}

impl Provider for Claude {
    fn id(&self) -> &'static str {
        SERVICE
    }

    fn name(&self) -> &'static str {
        "Anthropic"
    }

    fn count<'a>(&'a self, question: &'a Question) -> BoxFuture<'a, Result<u64, ServiceFailure>> {
        self.counted(question).boxed()
    }

    fn ask<'a>(
        &'a self,
        question: &'a Question,
        max_tokens: u32,
    ) -> BoxFuture<'a, (Result<Said, SummaryFailure>, Option<Tokens>)> {
        self.answer(question, max_tokens).boxed()
    }
}
