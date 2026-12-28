//! The models of OpenAI, through its Responses API. There is no crate of the provider.
//! https://developers.openai.com/api/reference/resources/responses/methods/create

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Provider, Question, Said, SummaryFailure, Tokens, json_in, note_answer};
use crate::transcripts::asking::{Errors, Reply, ServiceFailure, client, has_one};
use crate::transcripts::settings::{Key, SummarySettings};

const ERRORS: Errors = Errors {
    service: "openai",
    codes,
    used_up: &[
        "insufficient_quota",
        "credit_balance_exhausted",
        "organization_spend_limit_exceeded",
        "project_spend_limit_exceeded",
        "api_key_spend_limit_exceeded",
        "organization_usage_limit_exceeded",
    ],
    refused: &["data_residency_mismatch"],
};
/// It does not want to work on what was said. Its page says that `invalid_prompt` can also be a mistake in the request. But
/// nothing in our requests is different from one talk to the next except for what was said.
const DECLINED: [&str; 3] = [
    "invalid_prompt",
    "bio_policy",
    "misalignment_policy_violation",
];

pub struct OpenAi {
    client: Client,
    url: String,
    key: Key,
    model: String,
}

impl OpenAi {
    pub fn new(settings: &SummarySettings) -> anyhow::Result<Self> {
        Ok(Self {
            client: client(&settings.url)?,
            url: settings.url.clone(),
            key: settings.key.clone(),
            model: settings.model.clone(),
        })
    }

    /// The part that is counted.
    fn request(&self, question: &Question) -> Value {
        json!({
            "model": self.model,
            "instructions": question.system,
            "input": question.text,
            // Without it each model does something else, down to no thinking at all.
            "reasoning": {"effort": "medium"},
            "text": {"format": {
                "type": "json_schema", "name": "summary", "strict": true, "schema": question.schema
            }}
        })
    }

    async fn sent(&self, path: &str, body: &Value) -> Result<Reply, ServiceFailure> {
        let address = format!("{}/v1/{path}", self.url);
        let request = self.client.post(address).bearer_auth(self.key.expose());
        ERRORS.sent(request.json(body)).await
    }

    /// Its page says that this is the exact number.
    async fn counted(&self, question: &Question) -> Result<u64, ServiceFailure> {
        let request = self.request(question);
        let body = ERRORS.body(self.sent("responses/input_tokens", &request).await?)?;
        let counted: Counted = ERRORS.read(&body)?;
        Ok(counted.input_tokens)
    }

    async fn answer(&self, question: &Question, max_tokens: u32) -> Result<Answer, SummaryFailure> {
        let mut request = self.request(question);
        request["max_output_tokens"] = json!(max_tokens);
        // Otherwise it keeps the talk and the summary for whoever has the key.
        request["store"] = json!(false);
        // With no place in it that is marked, nothing goes into a cache. That costs a quarter more than to read the talk,
        // and nobody asks the same again.
        request["prompt_cache_options"] = json!({"mode": "explicit"});
        let reply = self.sent("responses", &request).await?;
        let has_declined = ERRORS.has(&reply, &DECLINED);
        match ERRORS.body(reply) {
            Err(_) if has_declined => Err(SummaryFailure::Declined),
            body => Ok(ERRORS.read(&body?)?),
        }
    }
}

/// Out of `{"error": {"type": …, "code": …}}`. Either can be missing.
fn codes(error: &Value) -> Vec<&str> {
    let codes = ["type", "code"].map(|name| error["error"][name].as_str());
    codes.into_iter().flatten().collect()
}

#[derive(Deserialize)]
struct Counted {
    input_tokens: u64,
}

#[derive(Deserialize)]
struct Answer {
    /// Its page does not promise it. Without it nobody knows whether the model has ended.
    status: Option<String>,
    model: String,
    /// Of many kinds, such as what the model has thought. Only the messages are read.
    #[serde(default)]
    output: Vec<Value>,
    #[serde(default)]
    incomplete_details: Value,
    #[serde(default)]
    error: Value,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    /// Also those that were written into a cache or read there.
    input_tokens: u64,
    /// Thinking is in it.
    output_tokens: u64,
}

impl Answer {
    fn tokens(&self) -> Option<Tokens> {
        let tokens = |usage: &Usage| Tokens {
            read: usage.input_tokens,
            written: usage.output_tokens,
        };
        self.usage.as_ref().map(tokens)
    }

    /// Only what the model has ended by itself counts, whatever the rest looks like.
    fn said(self) -> Result<Said, SummaryFailure> {
        // A model can say on the way what it is about to do.
        let is_answer = |item: &&Value| item["type"] == "message" && item["phase"] != "commentary";
        let messages = self.output.iter().filter(is_answer);
        let parts = messages.filter_map(|message| message["content"].as_array());
        let parts: Vec<&Value> = parts.flatten().collect();
        // It has said so in its own words, and has completed that.
        if parts.iter().any(|part| part["type"] == "refusal") {
            return Err(SummaryFailure::Declined);
        }
        let reason = self.incomplete_details["reason"].as_str();
        match (self.status.as_deref(), reason) {
            (Some("completed"), _) => {
                let texts = parts.iter().filter(|part| part["type"] == "output_text");
                let text: String = texts.filter_map(|part| part["text"].as_str()).collect();
                Ok(Said {
                    json: json_in(&text)?,
                    model: self.model,
                })
            }
            (Some("incomplete"), Some("max_output_tokens")) => Err(SummaryFailure::TooShort),
            (Some("incomplete"), Some("content_filter")) => Err(SummaryFailure::Declined),
            (Some("failed"), _) => {
                let code = self.error["code"].as_str().unwrap_or_default();
                if has_one(&[code], &DECLINED) {
                    return Err(SummaryFailure::Declined);
                }
                let message = self.error["message"].as_str().unwrap_or_default();
                Err(ERRORS.failed(&[code], message).into())
            }
            _ => Err(SummaryFailure::Unusable("another status")),
        }
    }
}

impl Provider for OpenAi {
    fn id(&self) -> &'static str {
        ERRORS.service
    }

    fn name(&self) -> &'static str {
        "OpenAI"
    }

    fn count<'a>(&'a self, question: &'a Question) -> BoxFuture<'a, Result<u64, ServiceFailure>> {
        self.counted(question).boxed()
    }

    fn ask<'a>(
        &'a self,
        question: &'a Question,
        max_tokens: u32,
    ) -> BoxFuture<'a, (Result<Said, SummaryFailure>, Option<Tokens>)> {
        async move {
            match self.answer(question, max_tokens).await {
                Ok(answer) => {
                    let tokens = answer.tokens();
                    note_answer(ERRORS.service, answer.status.as_deref(), tokens);
                    (answer.said(), tokens)
                }
                Err(failure) => (Err(failure), None),
            }
        }
        .boxed()
    }
}
