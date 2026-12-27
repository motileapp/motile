//! What an agent's MCP request asks. The gateway decides by it what the agent may do, so a body that
//! the MCP server could read as anything else is refused.

use std::fmt;

use anyhow::{Context, bail};
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::folded;

const CALL: &str = "tools/call";
pub const BATCHED: &str =
    "Motile takes one tool call per request, so nothing in this batch ran. Send each call on its own.";

/// What the agent's message asks, as much as the gateway reads of it.
#[derive(Default)]
pub struct Asked {
    pub method: Option<String>,
    pub id: Option<Value>,
    pub tool: Option<String>,
    pub arguments: Value,
    /// The page of a list it asks for, unless it is the first.
    pub cursor: Option<String>,
}

/// A request that isn't passed on.
pub struct Refused {
    pub status: u16,
    pub answer: Value,
    /// The tool calls in it, refused as `BATCHED`.
    pub calls: Vec<Asked>,
}

impl Asked {
    /// A batch without a tool call asks nothing the gateway has to know of. One with a call is refused:
    /// only one old revision of MCP has batches, and no agent sends them.
    pub fn of(headers: &[(String, String)], body: &[u8]) -> Result<Self, Refused> {
        let batch = match read(headers, body) {
            Ok(Body::Message(asked)) => return Ok(asked),
            Ok(Body::Batch(batch)) => batch,
            Err(error) => return Err(Refused::unreadable(&error)),
        };
        if !batch.iter().any(Self::is_call) {
            return Ok(Self::default());
        }
        Err(Refused::batch(batch))
    }

    pub fn is(&self, method: &str) -> bool {
        self.method.as_deref() == Some(method)
    }

    pub fn is_call(&self) -> bool {
        self.is(CALL)
    }

    fn of_message(message: &str) -> anyhow::Result<Self> {
        let fields: Fields = serde_json::from_str(message)?;
        let method: Option<String> = fields.get("method")?.map(serde_json::from_str).transpose()?;
        let id = fields.get("id")?.map(serde_json::from_str).transpose()?;
        let params = fields.get("params")?.unwrap_or("null");
        let asked = Self { method, id, ..Self::default() };
        if !asked.method.as_deref().is_some_and(|method| folded(method) == folded(CALL)) {
            let params: Value = serde_json::from_str(params).unwrap_or_default();
            return Ok(Self { cursor: params["cursor"].as_str().map(String::from), ..asked });
        }
        if !asked.is_call() {
            bail!("it writes {CALL} another way");
        }
        let params: Fields = serde_json::from_str(params).unwrap_or_default();
        let arguments = params.get("arguments")?.unwrap_or("null");
        Ok(Self {
            tool: params.get("name")?.and_then(|name| serde_json::from_str(name).ok()),
            arguments: serde_json::from_str(arguments).unwrap_or_else(|_| Value::from(arguments)),
            ..asked
        })
    }
}

impl Refused {
    fn unreadable(error: &anyhow::Error) -> Self {
        let error = format!("Motile can't tell what this request asks, so it wasn't passed on: {error:#}.");
        Self { status: 400, answer: json_rpc_error(None, -32700, &error), calls: vec![] }
    }

    fn batch(batch: Vec<Asked>) -> Self {
        let requests = batch.iter().filter(|asked| asked.method.is_some() && asked.id.is_some());
        let answers: Vec<Value> = requests.map(|asked| json_rpc_error(asked.id.as_ref(), -32600, BATCHED)).collect();
        let (status, answer) = match answers.is_empty() {
            true => (400, json_rpc_error(None, -32600, BATCHED)),
            false => (200, Value::from(answers)),
        };
        let calls = batch.into_iter().filter(Asked::is_call).collect();
        Self { status, answer, calls }
    }
}

fn json_rpc_error(id: Option<&Value>, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

enum Body {
    Message(Asked),
    Batch(Vec<Asked>),
}

fn read(headers: &[(String, String)], body: &[u8]) -> anyhow::Result<Body> {
    let body = body.trim_ascii();
    if body.is_empty() {
        return Ok(Body::Message(Asked::default()));
    }
    if !headers.iter().all(|(name, value)| leaves_plain_json(name, value)) {
        bail!("it isn't plain JSON in UTF-8");
    }
    let body = std::str::from_utf8(body)?;
    if !body.starts_with('[') {
        return Ok(Body::Message(Asked::of_message(body)?));
    }
    let batch: Vec<&RawValue> = serde_json::from_str(body)?;
    let batch = batch.into_iter().map(|message| Asked::of_message(message.get()));
    Ok(Body::Batch(batch.collect::<Result<_, _>>().context("in its batch")?))
}

/// Whether a body with this header is read as the bytes it has, in UTF-8.
fn leaves_plain_json(name: &str, value: &str) -> bool {
    match name.to_ascii_lowercase().as_str() {
        "content-encoding" => false,
        "content-type" => {
            let value = value.to_ascii_lowercase().replace('"', "").replace("charset=utf-8", "");
            !value.contains("charset")
        }
        _ => true,
    }
}

/// An object's values by their keys, each as it is written, so that one the gateway can't read, as a
/// text with half an emoji, doesn't hide the others.
#[derive(Default)]
struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'a> Fields<'a> {
    /// The value of `name`. Fails if it is there twice or in other letters, of which MCP servers read
    /// different ones.
    fn get(&self, name: &str) -> anyhow::Result<Option<&'a str>> {
        let mut alike = self.0.iter().filter(|(key, _)| folded(key) == folded(name));
        match (alike.next(), alike.next()) {
            (None, _) => Ok(None),
            (Some((key, value)), None) if key == name => Ok(Some(value.get())),
            (Some(_), None) => bail!("it writes {name} another way"),
            (Some(_), Some(_)) => bail!("it has more than one {name}"),
        }
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for Fields<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object;

        impl<'de> Visitor<'de> for Object {
            type Value = Fields<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }

        deserializer.deserialize_map(Object)
    }
}
