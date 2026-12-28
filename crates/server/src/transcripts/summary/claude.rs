//! Claude by Anthropic, through the crate of the provider.

use std::time::Duration;

use anthropic::error::{ApiErrorKind, ErrorCode};
use anthropic::types::beta::AnthropicBeta;
use anthropic::types::beta::messages::{
    BetaEffortLevel, BetaFallbacksParam, BetaJsonOutputFormat, BetaMessage, BetaMessageParam,
    BetaOutputConfig, BetaStopReason, BetaUsage, MessageCountTokensParams, MessageCreateParams,
};
use anthropic::{Client, Error};
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use tracing::info;

use super::{
    Answered, MAX_TOKENS, SYSTEM, Summarizer, SummaryFailure, Talk, Units, question, schema,
};
use crate::transcripts::settings::{SummarySettings, is_here};
use crate::transcripts::speech::{MAX_ANSWER, ServiceFailure, is_a_name, note};

const SERVICE: &str = "anthropic";
const PATIENCE: Duration = Duration::from_secs(10 * 60);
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
    patience: Duration,
}

/// What was used, by all attempts of one request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub read: u64,
    pub written: u64,
}

impl Tokens {
    pub fn units(self) -> Units {
        Units(self.read + 5 * self.written)
    }

    fn of(usage: &BetaUsage) -> Self {
        let number = |tokens: Option<i64>| tokens.and_then(|n| u64::try_from(n).ok()).unwrap_or(0);
        let attempts = usage.iterations.iter().flatten().map(|attempt| Self {
            read: number(attempt.input_tokens())
                + number(attempt.cache_creation_input_tokens())
                + number(attempt.cache_read_input_tokens()),
            written: number(attempt.output_tokens()),
        });
        let sum = |a: Self, b: Self| Self {
            read: a.read + b.read,
            written: a.written + b.written,
        };
        // The numbers beside them are those of the last attempt alone.
        attempts.reduce(sum).unwrap_or_else(|| Self {
            read: number(Some(usage.input_tokens))
                + number(usage.cache_creation_input_tokens)
                + number(usage.cache_read_input_tokens),
            written: number(Some(usage.output_tokens)),
        })
    }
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
            patience: PATIENCE,
        })
    }

    /// For the tests, which cannot wait that long.
    pub fn with_patience(self, patience: Duration) -> Self {
        Self { patience, ..self }
    }

    /// The part that is counted.
    fn request(&self, talk: &Talk, max_tokens: u32) -> MessageCreateParams {
        let question = BetaMessageParam::user(question(talk));
        let output = BetaOutputConfig::new()
            .effort(BetaEffortLevel::Medium)
            .format(BetaJsonOutputFormat::new(schema()));
        MessageCreateParams::new(&*self.model, [question], i64::from(max_tokens))
            .system(SYSTEM)
            .output_config(output)
    }

    /// All in one answer, or nothing: the time that the crate waits begins anew with everything that comes.
    async fn in_time<T, E: Into<Error>>(
        &self,
        answer: impl Future<Output = Result<T, E>>,
    ) -> Result<T, ServiceFailure> {
        match tokio::time::timeout(self.patience, answer).await {
            Ok(answer) => answer.map_err(|error| failure(&error.into())),
            Err(_) => {
                let said = format!("no whole answer in {} seconds", self.patience.as_secs());
                Err(ServiceFailure::unanswered(SERVICE, said, false, true))
            }
        }
    }

    async fn counted(&self, talk: &Talk) -> Result<u64, ServiceFailure> {
        let request = self.request(talk, MAX_TOKENS[0]);
        let request = MessageCountTokensParams::from(&request);
        let answer = self.client.beta().messages().count_tokens(request);
        let tokens = self.in_time(answer.into_future()).await?.input_tokens;
        tokens.try_into().map_err(|_| {
            let said = format!("the service has counted {tokens} tokens");
            ServiceFailure::unanswered(SERVICE, said, false, false)
        })
    }

    /// Like `summarize`, for whoever wants to know both numbers.
    pub async fn ask(
        &self,
        talk: &Talk,
        max_tokens: u32,
    ) -> (Result<Answered, SummaryFailure>, Option<Tokens>) {
        // If the model declines, another one answers in the same call. The provider decides which one.
        let request = self
            .request(talk, max_tokens)
            .add_beta(AnthropicBeta::ServerSideFallback2026_07_01)
            .fallbacks(BetaFallbacksParam::Default);
        let messages = self.client.beta().messages();
        let answer = async {
            let stream = messages.create_stream(request).accumulate().await?;
            Ok::<_, Error>(stream.final_message().await?)
        };
        match self.in_time(answer).await {
            Ok(message) => {
                let tokens = Tokens::of(&message.usage);
                let stop_reason = message.stop_reason.as_ref().map(BetaStopReason::as_str);
                info!(
                    service = SERVICE,
                    stop_reason = stop_reason.filter(is_a_name),
                    read = tokens.read,
                    written = tokens.written,
                    "a model has answered"
                );
                (answered(&message), Some(tokens))
            }
            // What had come until then says less than what is billed.
            Err(failure) => (Err(SummaryFailure::Service(failure)), None),
        }
    }
}

/// Only what the model has ended by itself counts, whatever the rest looks like.
fn answered(message: &BetaMessage) -> Result<Answered, SummaryFailure> {
    match &message.stop_reason {
        Some(BetaStopReason::EndTurn) => match message.parse_output() {
            Ok(draft) => Ok(Answered {
                draft,
                model: message.model.as_str().to_owned(),
            }),
            // The error would show what the model has written.
            Err(_) => Err(SummaryFailure::Unusable("not in the form of the schema")),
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

impl Summarizer for Claude {
    fn id(&self) -> &'static str {
        SERVICE
    }

    fn name(&self) -> &'static str {
        "Anthropic"
    }

    fn outside(&self) -> bool {
        true
    }

    fn patience(&self) -> Duration {
        self.patience
    }

    fn count<'a>(&'a self, talk: &'a Talk) -> BoxFuture<'a, Result<u64, ServiceFailure>> {
        self.counted(talk).boxed()
    }

    fn summarize<'a>(
        &'a self,
        talk: &'a Talk,
        max_tokens: u32,
    ) -> BoxFuture<'a, (Result<Answered, SummaryFailure>, Option<Units>)> {
        async move {
            let (answer, tokens) = self.ask(talk, max_tokens).await;
            (answer, tokens.map(Tokens::units))
        }
        .boxed()
    }
}
