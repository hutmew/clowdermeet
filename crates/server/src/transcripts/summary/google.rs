//! The models of Google, through its Interactions API. There is no crate of the provider.
//! https://aistudio.google.com/api-reference/interactions-api/create-interaction?api-version=v1

use anyhow::Context;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use super::{Provider, Question, Said, SummaryFailure, Tokens, json_in, note_answer};
use crate::transcripts::asking::{Errors, Reply, ServiceFailure, client, has_one};
use crate::transcripts::settings::{Key, SummarySettings};

const ERRORS: Errors = Errors {
    service: "google",
    codes,
    used_up: &["payment_required", "quota_exceeded"],
    // The first two are an account that is not ready, such as one where no payment is set up. The last one is a key that is
    // none. The interactions have a status for that, and the counting, which is older, says 400.
    refused: &[
        "failed_precondition",
        "FAILED_PRECONDITION",
        "API_KEY_INVALID",
    ],
};
/// It does not want to work on what was said. Its page about errors has more of them, for pictures, and the one about
/// safety has `jailbreak`.
const DECLINED: [&str; 8] = [
    "safety",
    "jailbreak",
    "recitation",
    "language",
    "prohibited_content",
    "spii",
    "blocklist",
    "content_blocked",
];

pub struct Google {
    client: Client,
    url: Url,
    key: Key,
    model: String,
}

impl Google {
    pub fn new(settings: &SummarySettings) -> anyhow::Result<Self> {
        Ok(Self {
            client: client(&settings.url)?,
            url: Url::parse(&settings.url).context("SUMMARY_URL is no address")?,
            key: settings.key.clone(),
            model: settings.model.clone(),
        })
    }

    /// The parts are encoded, so a model with a strange name leads to no other place.
    fn address(&self, parts: &[&str]) -> Url {
        let mut url = self.url.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().push("v1").extend(parts);
        }
        url
    }

    async fn sent(&self, parts: &[&str], body: &Value) -> Result<Reply, ServiceFailure> {
        let request = self.client.post(self.address(parts));
        let request = request.header("x-goog-api-key", self.key.expose());
        ERRORS.sent(request.json(body)).await
    }

    /// Nothing there counts a whole interaction. What can be counted are texts, so it gets everything that the model will
    /// read as texts.
    async fn counted(&self, question: &Question) -> Result<u64, ServiceFailure> {
        let schema = question.schema.to_string();
        let texts = [question.system, &schema, &question.text];
        let parts = texts.map(|text| json!({ "text": text }));
        let request = json!({"contents": [{"role": "user", "parts": parts}]});
        let of_model = format!("{}:countTokens", self.model);
        let body = ERRORS.body(self.sent(&["models", &of_model], &request).await?)?;
        let counted: Counted = ERRORS.read(&body)?;
        Ok(with_room(counted.total_tokens))
    }

    fn request(&self, question: &Question, max_tokens: u32) -> Value {
        json!({
            "model": self.model,
            "system_instruction": question.system,
            "input": question.text,
            "generation_config": {"max_output_tokens": max_tokens, "thinking_level": "medium"},
            "response_format": {
                "type": "text", "mime_type": "application/json", "schema": question.schema
            },
            // Otherwise it keeps the talk and the summary for whoever has the key.
            "store": false,
            // Nobody asks the same again. Its models of Gemini 4 take a quarter more for what is written into a cache, from
            // 12 January 2027 on. Its pages do not say which models know this field.
            "cache_control": {"mode": "off"}
        })
    }
}

/// The provider writes something of its own around what we send, and says nowhere how much. As soon as there is an answer,
/// what it says about its tokens takes the place of this.
fn with_room(tokens: u64) -> u64 {
    tokens + tokens / 20 + 1_000
}

/// Out of `{"error": {"code": "rate_limit_exceeded"}}`. The counting has another form, where the code is a number:
/// `{"error": {"code": 400, "status": "INVALID_ARGUMENT", "details": [{"reason": "API_KEY_INVALID"}]}}`.
fn codes(error: &Value) -> Vec<&str> {
    let error = &error["error"];
    let details = error["details"].as_array().into_iter().flatten();
    let reasons = details.map(|detail| detail["reason"].as_str());
    let codes = ["code", "status"].map(|name| error[name].as_str());
    codes.into_iter().chain(reasons).flatten().collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Counted {
    total_tokens: u64,
}

#[derive(Deserialize)]
struct Answer {
    status: String,
    /// Its page does not promise it.
    model: Option<String>,
    /// Of many kinds, such as what the model has thought. Only its output is read.
    #[serde(default)]
    steps: Vec<Value>,
    #[serde(default)]
    errors: Vec<Problem>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Problem {
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

/// Those that are left out are none.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    total_input_tokens: u64,
    total_tool_use_tokens: u64,
    total_output_tokens: u64,
    /// Not among those of the output, and they cost the same.
    total_thought_tokens: u64,
}

impl Answer {
    fn tokens(&self) -> Option<Tokens> {
        let tokens = |usage: &Usage| Tokens {
            read: usage.total_input_tokens + usage.total_tool_use_tokens,
            written: usage.total_output_tokens + usage.total_thought_tokens,
        };
        self.usage.as_ref().map(tokens)
    }

    /// Only what the model has ended by itself counts, whatever the rest looks like.
    fn said(self, asked: &str) -> Result<Said, SummaryFailure> {
        // One page has them as names, and another one as an address with the name at its end.
        let codes = self.errors.iter();
        let codes = codes.map(|error| error.code.rsplit(['/', '#']).next().unwrap_or_default());
        let codes: Vec<&str> = codes.collect();
        // Its pages do not say which status it has then.
        if has_one(&codes, &DECLINED) {
            return Err(SummaryFailure::Declined);
        }
        match &*self.status {
            "completed" => {
                let steps = self.steps.iter();
                let output = steps.filter(|step| step["type"] == "model_output");
                let parts = output
                    .filter_map(|step| step["content"].as_array())
                    .flatten();
                let texts = parts.filter(|part| part["type"] == "text");
                let text: String = texts.filter_map(|part| part["text"].as_str()).collect();
                Ok(Said {
                    json: json_in(&text)?,
                    model: self.model.unwrap_or_else(|| asked.to_owned()),
                })
            }
            // The second one is what a model has at most in one answer. Another request could get the rest.
            "incomplete" | "requires_continuation" => Err(SummaryFailure::TooShort),
            "failed" => {
                let message = self.errors.last().map(|error| &*error.message);
                Err(ERRORS.failed(&codes, message.unwrap_or_default()).into())
            }
            _ => Err(SummaryFailure::Unusable("another status")),
        }
    }
}

impl Provider for Google {
    fn id(&self) -> &'static str {
        ERRORS.service
    }

    fn name(&self) -> &'static str {
        "Google"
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
            let request = self.request(question, max_tokens);
            let reply = match self.sent(&["interactions"], &request).await {
                Ok(reply) => reply,
                Err(failure) => return (Err(failure.into()), None),
            };
            // Its page about billing says that nothing is billed for an answer with 4xx or 5xx. Another one says that
            // an interaction that has failed is paid for as far as it got, which a 5xx can be.
            let is_free = reply.status.is_client_error();
            let has_declined = ERRORS.has(&reply, &DECLINED);
            let body = ERRORS.body(reply);
            match body.and_then(|body| ERRORS.read::<Answer>(&body)) {
                Ok(answer) => {
                    let tokens = answer.tokens();
                    note_answer(ERRORS.service, Some(&answer.status), tokens);
                    (answer.said(&self.model), tokens)
                }
                Err(failure) => {
                    let failure = match has_declined {
                        true => SummaryFailure::Declined,
                        false => failure.into(),
                    };
                    (Err(failure), is_free.then(Tokens::default))
                }
            }
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcripts::TextSettings;

    /// Whoever writes a name of a model into the settings decides about nothing but that.
    #[test]
    fn a_model_leads_to_no_other_place() {
        for (model, expected) in [
            ("gemini-helium", "gemini-helium:countTokens"),
            ("../files?x#y", "..%2Ffiles%3Fx%23y:countTokens"),
        ] {
            let settings = TextSettings::read(|name| {
                let value = match name {
                    "SPEECH_SERVICE" => "elevenlabs",
                    "SUMMARY_SERVICE" => "google",
                    "SPEECH_KEY" | "SUMMARY_KEY" => "key",
                    "SUMMARY_MODEL" => model,
                    "SUMMARY_URL" => "https://example.com/below/",
                    _ => return None,
                };
                Some(value.to_owned())
            });
            let settings = settings.unwrap().unwrap().summary.unwrap();
            let google = Google::new(&settings).unwrap();
            let address = google.address(&["models", &format!("{model}:countTokens")]);
            let expected = format!("https://example.com/below/v1/models/{expected}");
            assert_eq!(address.as_str(), expected);
        }
    }

    #[test]
    fn an_error_is_known_in_both_forms() {
        let error = json!({"error": {"code": "quota_exceeded", "message": "a"}});
        assert_eq!(codes(&error), ["quota_exceeded"]);
        let error = json!({"error": {
            "code": 400, "message": "a", "status": "INVALID_ARGUMENT",
            "details": [{"reason": "API_KEY_INVALID"}, {"locale": "en-US"}]
        }});
        assert_eq!(codes(&error), ["INVALID_ARGUMENT", "API_KEY_INVALID"]);
        assert_eq!(codes(&json!(["nothing"])), [""; 0]);
    }
}
