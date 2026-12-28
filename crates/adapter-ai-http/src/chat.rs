//! Chat completions: the shape OpenAI made common, which Groq takes too.
use adapter_ai::{Failure, Question};
use kernel_api::assistant::{AiAnswer, AiUse};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Api, given, role};

/// Some models write their thinking in front of the answer, between these.
const THINKING: (&str, &str) = ("<think>", "</think>");

/// What is read of an answer. A field that is not there is a lost answer: what was used must be known.
#[derive(Deserialize)]
struct Said {
    choices: Vec<Choice>,
    usage: Usage,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
    finish_reason: String,
}

#[derive(Deserialize)]
struct Message {
    /// `null` when there is none.
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize)]
struct Usage {
    prompt_tokens: i64,
    completion_tokens: i64,
}

/// The answer is what follows the last thinking, which some models do not open; one still open at the end hides what
/// follows it. A word before a thinking is lost with it: better than showing the thinking. So is what stands before the
/// tag in an answer that is about the tag itself.
fn spoken(text: &str) -> &str {
    let answer = text
        .rsplit_once(THINKING.1)
        .map_or(text, |(_, after)| after);
    let answer = answer.split_once(THINKING.0).map_or(answer, |(b, _)| b);
    answer.trim()
}

/// One question to `path`. `more` is what this provider takes besides.
pub(crate) async fn ask(
    api: &Api,
    path: &str,
    q: Question<'_>,
    more: Option<(&str, Value)>,
) -> Result<(AiAnswer, AiUse), Failure> {
    let told = Some(&q.request.instructions).filter(|i| !i.is_empty());
    let told = told.map(|i| json!({ "role": "system", "content": i }));
    let said = q.request.messages.iter();
    let said = said.map(|m| json!({ "role": role(m.speaker), "content": m.text }));
    let messages: Vec<_> = told.into_iter().chain(said).collect();
    let mut body = json!({
        "model": q.model,
        "max_completion_tokens": q.answer_max_tokens,
        "messages": messages,
    });
    if let Some((name, value)) = more {
        body[name] = value;
    }
    let key = ("authorization", format!("Bearer {}", q.key.expose()));
    let said: Said = api.post(path, key, &[], &body).await?;
    let used = AiUse {
        tokens_in: said.usage.prompt_tokens,
        tokens_out: said.usage.completion_tokens,
    };
    // It declined, perhaps after a few words: those are not an answer.
    let choice = said.choices.into_iter().next();
    let Some(choice) = choice.filter(|c| c.finish_reason != "content_filter") else {
        return Err(Failure::NoText(used));
    };
    let text = choice.message.content.unwrap_or_default();
    let complete = choice.finish_reason == "stop";
    given(spoken(&text).to_string(), complete, used)
}
