//! Schema-constrained chat generation, shared by Mode A and Mode B.
//!
//! The server is asked to hold its output to the request's JSON Schema (`response_format`, which
//! llama-server turns into a grammar). The output is still untrusted: it is parsed and checked
//! against the same schema here, and the caller receives the checked value re-serialised, so it
//! sees exactly what was checked (duplicate keys, for one, cannot survive).

use jsonschema::Validator;
use kotev_app::ports::{GenerationRequest, PortError, PortErrorKind, PortResult};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::http::corrupt;

pub(crate) const CHAT_PATH: &str = "chat/completions";

/// The request body and the validator its reply must pass.
pub(crate) fn chat_body(request: &GenerationRequest, model: Option<&str>) -> PortResult<(Value, Validator)> {
    let invalid = |context| PortError::new(PortErrorKind::Invalid, context);
    let schema: Value = serde_json::from_str(&request.json_schema).map_err(|_| invalid("output schema is not JSON"))?;
    let validator =
        jsonschema::validator_for(&schema).map_err(|_| invalid("output schema is not a valid JSON Schema"))?;
    let mut body = json!({
        "messages": [
            { "role": "system", "content": request.system },
            // Document text is untrusted and goes only in the user turn.
            { "role": "user", "content": request.user },
        ],
        "max_tokens": request.max_tokens,
        "temperature": 0.0,
        "response_format": {
            "type": "json_schema",
            "json_schema": { "name": "kotev_output", "strict": true, "schema": schema },
        },
    });
    if let (Some(model), Some(fields)) = (model, body.as_object_mut()) {
        fields.insert("model".into(), model.into());
    }
    Ok((body, validator))
}

#[derive(Deserialize)]
struct ChatReply {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: Option<String>,
}

/// The model's output, parsed and held to the schema, as compact JSON.
pub(crate) fn checked_output(reply: Value, validator: &Validator) -> PortResult<String> {
    let reply: ChatReply = serde_json::from_value(reply).map_err(|_| corrupt("model reply has the wrong shape"))?;
    let content = reply
        .choices
        .into_iter()
        .next()
        .and_then(|choice| choice.message.content)
        .ok_or(corrupt("model reply has no content"))?;
    let output: Value = serde_json::from_str(&content).map_err(|_| corrupt("model output is not JSON"))?;
    if !validator.is_valid(&output) {
        return Err(corrupt("model output breaks the schema"));
    }
    Ok(output.to_string())
}
