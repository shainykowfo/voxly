//! Провайдеры моделей для агента: Groq, OpenRouter, OpenAI, Ollama (OpenAI-compatible),
//! Anthropic (Messages API) и Gemini (generateContent). Один нейтральный формат сообщений
//! и инструментов, конвертеры в формат каждого провайдера. Ключи не логируются.
use serde_json::{json, Value};
use std::time::Duration;

pub const PROVIDERS: &[&str] = &["chatgpt", "groq", "openrouter", "openai", "anthropic", "gemini", "ollama"];

pub fn norm(provider: &str) -> String {
    let p = provider.trim().to_lowercase();
    if PROVIDERS.contains(&p.as_str()) {
        p
    } else {
        "groq".into()
    }
}

pub fn provider_label(provider: &str) -> &'static str {
    match norm(provider).as_str() {
        "chatgpt" => "ChatGPT plan",
        "openrouter" => "OpenRouter",
        "openai" => "OpenAI",
        "anthropic" => "Anthropic",
        "gemini" => "Gemini",
        "ollama" => "Ollama",
        _ => "Groq",
    }
}

pub fn requires_key(provider: &str) -> bool {
    !matches!(norm(provider).as_str(), "ollama" | "chatgpt")
}

pub fn default_model(provider: &str) -> &'static str {
    match norm(provider).as_str() {
        "chatgpt" => "default",
        "openrouter" => "anthropic/claude-sonnet-4.6",
        "openai" => "gpt-4.1",
        "anthropic" => "claude-sonnet-4-6",
        "gemini" => "gemini-2.5-flash",
        "ollama" => "qwen3:8b",
        _ => crate::settings::DEFAULT_AGENT_MODEL,
    }
}

/// Подсказки моделей в UI (можно ввести любую свою).
pub fn model_suggestions(provider: &str) -> &'static [&'static str] {
    match norm(provider).as_str() {
        "chatgpt" => &["default", "gpt-6-luna", "gpt-5.6-luna", "gpt-5.6-terra"],
        "openrouter" => &["anthropic/claude-sonnet-4.6", "anthropic/claude-opus-4.6", "anthropic/claude-haiku-4.5", "google/gemini-3.5-flash", "google/gemini-3.1-pro-preview", "openai/gpt-5"],
        "openai" => &["gpt-5", "gpt-5-mini", "gpt-4.1", "gpt-4o"],
        "anthropic" => &["claude-sonnet-4-6", "claude-opus-4-6", "claude-haiku-4-5"],
        "gemini" => &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-3-flash-preview", "gemini-3-pro-preview"],
        "ollama" => &["qwen3:8b", "qwen3:14b", "llama3.1:8b", "llama3.2:3b", "mistral:7b"],
        _ => &["openai/gpt-oss-120b", "openai/gpt-oss-20b", "qwen/qwen3.8-27b"],
    }
}

pub fn vision_capable(provider: &str, model: &str) -> bool {
    let m = model.to_lowercase();
    match norm(provider).as_str() {
        "groq" => crate::groq::vision_model(model),
        "openai" => m.starts_with("gpt-4") || m.starts_with("gpt-5") || m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4"),
        "ollama" => ["llava", "vision", "vl", "gemma3", "minicpm", "moondream"].iter().any(|k| m.contains(k)),
        // Anthropic, Gemini и OpenRouter: почти все сильные модели принимают картинки
        _ => true,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Role {
    System,
    #[default]
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Аргументы — JSON-строка.
    pub args: String,
    /// Непрозрачная подпись Gemini thoughtSignature (для Gemini 3 thinking).
    pub signature: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Msg {
    pub role: Role,
    pub text: String,
    /// base64 JPEG без data:-префикса.
    pub images: Vec<String>,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: String,
    pub tool_name: String,
}

impl Msg {
    pub fn system(t: impl Into<String>) -> Self {
        Msg { role: Role::System, text: t.into(), ..Default::default() }
    }
    pub fn user(t: impl Into<String>) -> Self {
        Msg { role: Role::User, text: t.into(), ..Default::default() }
    }
    pub fn user_image(t: impl Into<String>, b64: String) -> Self {
        Msg { role: Role::User, text: t.into(), images: vec![b64], ..Default::default() }
    }
    pub fn assistant(t: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Msg { role: Role::Assistant, text: t.into(), tool_calls, ..Default::default() }
    }
    pub fn tool(id: &str, name: &str, text: impl Into<String>) -> Self {
        Msg { role: Role::Tool, tool_call_id: id.to_string(), tool_name: name.to_string(), text: text.into(), ..Default::default() }
    }
}

#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: u64,
}

#[derive(Debug, Clone)]
pub struct LlmError {
    /// HTTP-статус; 0 — сеть недоступна.
    pub status: u16,
    pub message: String,
}

fn base_url(provider: &str) -> &'static str {
    match norm(provider).as_str() {
        "openrouter" => "https://openrouter.ai/api/v1",
        "openai" => "https://api.openai.com/v1",
        "ollama" => "http://127.0.0.1:11434/v1",
        _ => crate::groq::BASE,
    }
}

// ---------------- OpenAI-compatible (Groq, OpenRouter, OpenAI, Ollama) ----------------

pub fn openai_body(provider: &str, model: &str, msgs: &[Msg], tools: &[ToolDef]) -> Value {
    let p = norm(provider);
    let mut messages = Vec::new();
    for m in msgs {
        match m.role {
            Role::System => messages.push(json!({"role": "system", "content": m.text})),
            Role::User => {
                if m.images.is_empty() {
                    messages.push(json!({"role": "user", "content": m.text}));
                } else {
                    let mut parts = vec![json!({"type": "text", "text": m.text})];
                    for img in &m.images {
                        parts.push(json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{img}")}}));
                    }
                    messages.push(json!({"role": "user", "content": parts}));
                }
            }
            Role::Assistant => {
                let mut o = json!({"role": "assistant", "content": m.text});
                if !m.tool_calls.is_empty() {
                    o["tool_calls"] = json!(m
                        .tool_calls
                        .iter()
                        .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args}}))
                        .collect::<Vec<_>>());
                }
                messages.push(o);
            }
            Role::Tool => messages.push(json!({"role": "tool", "tool_call_id": m.tool_call_id, "content": m.text})),
        }
    }
    let m = model.to_lowercase();
    let openai_reasoning = p == "openai" && (m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4") || m.starts_with("gpt-5"));
    let mut body = json!({"model": model, "messages": messages});
    if openai_reasoning {
        body["max_completion_tokens"] = json!(3000);
    } else {
        body["max_tokens"] = json!(3000);
        body["temperature"] = json!(0.2);
    }
    if p == "ollama" {
        body["stream"] = json!(false);
    }
    if m.contains("gpt-oss") && (p == "groq" || p == "openrouter") {
        body["reasoning_effort"] = json!("low");
    }
    if !tools.is_empty() {
        body["tools"] = json!(tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
            .collect::<Vec<_>>());
        body["tool_choice"] = json!("auto");
    }
    body
}

pub fn openai_parse(v: &Value) -> Result<Reply, String> {
    let msg = &v["choices"][0]["message"];
    if msg.is_null() {
        return Err(format!("unexpected reply: {}", v.to_string().chars().take(200).collect::<String>()));
    }
    let text = msg["content"].as_str().unwrap_or("").to_string();
    let mut calls = Vec::new();
    if let Some(arr) = msg["tool_calls"].as_array() {
        for (i, tc) in arr.iter().enumerate() {
            let name = tc["function"]["name"].as_str().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let args = match &tc["function"]["arguments"] {
                Value::String(s) => s.clone(),
                Value::Null => "{}".into(),
                other => other.to_string(),
            };
            let id = tc["id"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| format!("call_{}", i + 1));
            calls.push(ToolCall { id, name, args, signature: None });
        }
    }
    let usage = v["usage"]["total_tokens"].as_u64().unwrap_or(0);
    Ok(Reply { text, tool_calls: calls, usage })
}

// ---------------- Anthropic (Messages API) ----------------

fn push_anthropic_user(messages: &mut Vec<Value>, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut() {
        if last["role"].as_str() == Some("user") {
            if let Some(arr) = last["content"].as_array_mut() {
                arr.extend(blocks);
                return;
            }
        }
    }
    messages.push(json!({"role": "user", "content": blocks}));
}

pub fn anthropic_body(model: &str, msgs: &[Msg], tools: &[ToolDef]) -> Value {
    let mut system: Vec<String> = Vec::new();
    let mut messages: Vec<Value> = Vec::new();
    for m in msgs {
        match m.role {
            Role::System => system.push(m.text.clone()),
            Role::User => {
                let mut blocks = Vec::new();
                if !m.text.is_empty() || m.images.is_empty() {
                    blocks.push(json!({"type": "text", "text": m.text}));
                }
                for img in &m.images {
                    blocks.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": img}}));
                }
                push_anthropic_user(&mut messages, blocks);
            }
            Role::Assistant => {
                let mut blocks = Vec::new();
                if !m.text.is_empty() {
                    blocks.push(json!({"type": "text", "text": m.text}));
                }
                for c in &m.tool_calls {
                    let input: Value = serde_json::from_str(&c.args).unwrap_or_else(|_| json!({}));
                    blocks.push(json!({"type": "tool_use", "id": c.id, "name": c.name, "input": input}));
                }
                if blocks.is_empty() {
                    continue;
                }
                messages.push(json!({"role": "assistant", "content": blocks}));
            }
            Role::Tool => {
                let block = if m.text.chars().count() > 30_000 {
                    json!({"type": "tool_result", "tool_use_id": m.tool_call_id, "content": m.text.chars().take(30_000).collect::<String>()})
                } else {
                    json!({"type": "tool_result", "tool_use_id": m.tool_call_id, "content": m.text})
                };
                push_anthropic_user(&mut messages, vec![block]);
            }
        }
    }
    let mut body = json!({"model": model, "max_tokens": 3000, "temperature": 0.2, "messages": messages});
    if !system.is_empty() {
        body["system"] = json!(system.join("\n\n"));
    }
    if !tools.is_empty() {
        body["tools"] = json!(tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters}))
            .collect::<Vec<_>>());
    }
    body
}

pub fn anthropic_parse(v: &Value) -> Result<Reply, String> {
    let Some(blocks) = v["content"].as_array() else {
        return Err(format!("unexpected reply: {}", v.to_string().chars().take(200).collect::<String>()));
    };
    let mut text = String::new();
    let mut calls = Vec::new();
    for b in blocks {
        match b["type"].as_str() {
            Some("text") => text.push_str(b["text"].as_str().unwrap_or("")),
            Some("tool_use") => {
                let name = b["name"].as_str().unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                let id = b["id"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| format!("call_{}", calls.len() + 1));
                let args = match &b["input"] {
                    Value::Null => "{}".into(),
                    other => other.to_string(),
                };
                calls.push(ToolCall { id, name, args, signature: None });
            }
            _ => {}
        }
    }
    let usage = v["usage"]["input_tokens"].as_u64().unwrap_or(0) + v["usage"]["output_tokens"].as_u64().unwrap_or(0);
    Ok(Reply { text, tool_calls: calls, usage })
}

// ---------------- Gemini (generateContent) ----------------

pub fn gemini_url(model: &str) -> String {
    let m = model.trim().trim_start_matches("models/");
    format!("https://generativelanguage.googleapis.com/v1beta/models/{m}:generateContent")
}

/// Gemini ждёт чередование user/model: соседние user-части (результаты инструментов, затем вопрос/скриншот) склеиваем.
fn push_gemini(contents: &mut Vec<Value>, role: &str, parts: Vec<Value>) {
    if parts.is_empty() {
        return;
    }
    if role == "user" {
        if let Some(last) = contents.last_mut() {
            if last["role"].as_str() == Some("user") {
                if let Some(arr_mut) = last["parts"].as_array_mut() {
                    arr_mut.extend(parts);
                    return;
                }
            }
        }
    }
    contents.push(json!({"role": role, "parts": parts}));
}

pub fn gemini_body(msgs: &[Msg], tools: &[ToolDef]) -> Value {
    let mut system: Vec<String> = Vec::new();
    let mut contents: Vec<Value> = Vec::new();
    for m in msgs {
        match m.role {
            Role::System => system.push(m.text.clone()),
            Role::User => {
                let mut parts = Vec::new();
                if !m.text.is_empty() || m.images.is_empty() {
                    parts.push(json!({"text": m.text}));
                }
                for img in &m.images {
                    parts.push(json!({"inlineData": {"mimeType": "image/jpeg", "data": img}}));
                }
                push_gemini(&mut contents, "user", parts);
            }
            Role::Assistant => {
                let mut parts = Vec::new();
                if !m.text.is_empty() {
                    parts.push(json!({"text": m.text}));
                }
                for c in &m.tool_calls {
                    let args: Value = serde_json::from_str(&c.args).unwrap_or_else(|_| json!({}));
                    let mut p = json!({"functionCall": {"name": c.name, "args": args}});
                    if let Some(sig) = &c.signature {
                        p["thoughtSignature"] = json!(sig);
                    }
                    parts.push(p);
                }
                push_gemini(&mut contents, "model", parts);
            }
            Role::Tool => {
                let name = if m.tool_name.is_empty() { "tool" } else { m.tool_name.as_str() };
                let fr = json!({"functionResponse": {"name": name, "response": {"result": m.text}}});
                push_gemini(&mut contents, "user", vec![fr]);
            }
        }
    }
    let mut body = json!({"contents": contents, "generationConfig": {"temperature": 0.2, "maxOutputTokens": 3000}});
    if !system.is_empty() {
        body["systemInstruction"] = json!({"parts": [{"text": system.join("\n\n")}]});
    }
    if !tools.is_empty() {
        let decls: Vec<Value> = tools
            .iter()
            .map(|t| {
                let empty_props = t.parameters["properties"].as_object().map(|o| o.is_empty()).unwrap_or(true);
                let mut d = json!({"name": t.name, "description": t.description});
                if !empty_props {
                    d["parameters"] = t.parameters.clone();
                }
                d
            })
            .collect();
        body["tools"] = json!([{"functionDeclarations": decls}]);
    }
    body
}

pub fn gemini_parse(v: &Value) -> Result<Reply, String> {
    let Some(parts) = v["candidates"][0]["content"]["parts"].as_array() else {
        let reason = v["promptFeedback"]["blockReason"].as_str().or_else(|| v["candidates"][0]["finishReason"].as_str()).unwrap_or("");
        return Err(format!("no answer{}: {}", if reason.is_empty() { String::new() } else { format!(" ({reason})") }, v.to_string().chars().take(200).collect::<String>()));
    };
    let mut text = String::new();
    let mut calls = Vec::new();
    for p in parts {
        if let Some(t) = p["text"].as_str() {
            text.push_str(t);
        }
        if let Some(fc) = p["functionCall"].as_object() {
            let name = fc.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let args = fc.get("args").cloned().unwrap_or_else(|| json!({})).to_string();
            let id = format!("call_{}", calls.len() + 1);
            calls.push(ToolCall { id, name, args, signature: p["thoughtSignature"].as_str().map(|s| s.to_string()) });
        }
    }
    let usage = v["usageMetadata"]["totalTokenCount"].as_u64().unwrap_or(0);
    Ok(Reply { text, tool_calls: calls, usage })
}

// ---------------- запрос и проверка ключа ----------------

fn err_message(provider: &str, status: u16, body: &str) -> String {
    let label = provider_label(provider);
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .or_else(|| v["message"].as_str())
                .or_else(|| v["detail"].as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| body.chars().take(240).collect());
    match status {
        401 | 403 => format!("Invalid {label} API key"),
        429 => format!("{label} rate limit: {msg}"),
        _ => format!("{label} {status}: {msg}"),
    }
}

fn short_err(e: reqwest::Error) -> String {
    e.without_url().to_string().chars().take(160).collect()
}

/// Один запрос к выбранному провайдеру (без ретраев — их делает агент).
pub async fn chat(http: &reqwest::Client, provider: &str, model: &str, key: &str, msgs: &[Msg], tools: &[ToolDef]) -> Result<Reply, LlmError> {
    let p = norm(provider);
    let label = provider_label(&p);
    let fail = |status: u16, message: String| LlmError { status, message };
    let mut rb = match p.as_str() {
        "anthropic" => http
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .json(&anthropic_body(model, msgs, tools)),
        "gemini" => http.post(gemini_url(model)).header("x-goog-api-key", key).json(&gemini_body(msgs, tools)),
        "ollama" => http.post(format!("{}/chat/completions", base_url(&p))).json(&openai_body(&p, model, msgs, tools)),
        "openrouter" => http
            .post(format!("{}/chat/completions", base_url(&p)))
            .bearer_auth(key)
            .header("X-Title", "Voxly")
            .json(&openai_body(&p, model, msgs, tools)),
        _ => http.post(format!("{}/chat/completions", base_url(&p))).bearer_auth(key).json(&openai_body(&p, model, msgs, tools)),
    };
    rb = rb.timeout(Duration::from_secs(90));
    let r = rb.send().await.map_err(|e| fail(0, format!("No connection to {label}: {}", short_err(e))))?;
    let st = r.status().as_u16();
    let txt = r.text().await.unwrap_or_default();
    if !(200..300).contains(&st) {
        return Err(fail(st, err_message(&p, st, &txt)));
    }
    let v: Value = serde_json::from_str(&txt).map_err(|e| fail(st, format!("{label}: bad JSON reply ({e})")))?;
    let reply = match p.as_str() {
        "anthropic" => anthropic_parse(&v),
        "gemini" => gemini_parse(&v),
        _ => openai_parse(&v),
    }
    .map_err(|e| fail(st, format!("{label}: {e}")))?;
    Ok(reply)
}

/// Проверить ключ провайдера лёгким запросом списка моделей (для сохранения в настройках).
pub async fn check_key(http: &reqwest::Client, provider: &str, key: &str) -> Result<(), String> {
    let p = norm(provider);
    let label = provider_label(&p);
    let key = key.trim();
    let rb = match p.as_str() {
        "ollama" => http.get("http://127.0.0.1:11434/api/tags"),
        "openrouter" => http.get("https://openrouter.ai/api/v1/key").bearer_auth(key),
        "openai" => http.get("https://api.openai.com/v1/models").bearer_auth(key),
        "anthropic" => http.get("https://api.anthropic.com/v1/models").header("x-api-key", key).header("anthropic-version", "2023-06-01"),
        "gemini" => http.get("https://generativelanguage.googleapis.com/v1beta/models").header("x-goog-api-key", key),
        _ => http.get(format!("{}/models", crate::groq::BASE)).bearer_auth(key),
    };
    let r = rb.timeout(Duration::from_secs(25)).send().await.map_err(|e| {
        if p == "ollama" {
            "Ollama is not running on this PC (start it and pull a tool-capable model)".to_string()
        } else {
            format!("Cannot reach {label}: {}", short_err(e))
        }
    })?;
    let st = r.status().as_u16();
    let body = r.text().await.unwrap_or_default();
    if (200..300).contains(&st) {
        Ok(())
    } else {
        Err(err_message(&p, st, &body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_msgs() -> Vec<Msg> {
        vec![
            Msg::system("You are Voxly."),
            Msg::user("open the chart"),
            Msg::assistant(
                "",
                vec![
                    ToolCall { id: "call_1".into(), name: "click".into(), args: r#"{"element_id":3}"#.into(), signature: None },
                    ToolCall { id: "call_2".into(), name: "scroll".into(), args: r#"{"direction":"down"}"#.into(), signature: None },
                ],
            ),
            Msg::tool("call_1", "click", "Clicked #3 button \"Chart\"."),
            Msg::tool("call_2", "scroll", "Scrolled down 3 notch(es)."),
            Msg::user_image("Screenshot of the screen:", "AAAA".into()),
        ]
    }

    fn sample_tools() -> Vec<ToolDef> {
        vec![
            ToolDef { name: "click".into(), description: "Click an element".into(), parameters: json!({"type": "object", "properties": {"element_id": {"type": "integer"}}, "required": ["element_id"]}) },
            ToolDef { name: "read_ui".into(), description: "Read UI".into(), parameters: json!({"type": "object", "properties": {}}) },
        ]
    }

    #[test]
    fn provider_meta() {
        assert_eq!(norm("OpenRouter"), "openrouter");
        assert_eq!(norm("nonsense"), "groq");
        assert_eq!(provider_label("anthropic"), "Anthropic");
        assert_eq!(default_model("openrouter"), "anthropic/claude-sonnet-4.6");
        assert!(!requires_key("ollama"));
        assert!(requires_key("gemini"));
        assert_eq!(gemini_url("models/gemini-2.5-flash"), "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent");
    }

    #[test]
    fn openai_shapes() {
        let msgs = sample_msgs();
        let tools = sample_tools();
        let body = openai_body("groq", "openai/gpt-oss-120b", &msgs, &tools);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][2]["tool_calls"][0]["function"]["name"], "click");
        assert_eq!(body["messages"][2]["tool_calls"][1]["function"]["name"], "scroll");
        assert_eq!(body["messages"][3]["tool_call_id"], "call_1");
        assert_eq!(body["messages"][4]["tool_call_id"], "call_2");
        assert_eq!(body["messages"][5]["content"][1]["type"], "image_url");
        assert!(body["messages"][5]["content"][1]["image_url"]["url"].as_str().unwrap().starts_with("data:image/jpeg;base64,AAAA"));
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["function"]["parameters"]["required"][0], "element_id");
        assert_eq!(body["tool_choice"], "auto");
        assert_eq!(body["reasoning_effort"], "low");
        // OpenAI reasoning: max_completion_tokens, без temperature
        let b2 = openai_body("openai", "gpt-5-mini", &msgs, &tools);
        assert!(b2.get("max_completion_tokens").is_some() && b2.get("max_tokens").is_none() && b2.get("temperature").is_none());
        // Ollama: stream false, без tools если пусто
        let b3 = openai_body("ollama", "qwen3:8b", &msgs, &[]);
        assert_eq!(b3["stream"], false);
        assert!(b3.get("tools").is_none());

        let reply = openai_parse(&json!({"choices": [{"message": {"content": "Hi", "tool_calls": [{"id": "c9", "type": "function", "function": {"name": "open_app", "arguments": "{\"name\":\"Brave\"}"}}]}}], "usage": {"total_tokens": 42}})).unwrap();
        assert_eq!(reply.text, "Hi");
        assert_eq!(reply.tool_calls[0].name, "open_app");
        assert_eq!(reply.tool_calls[0].args, "{\"name\":\"Brave\"}");
        assert_eq!(reply.usage, 42);
    }

    #[test]
    fn anthropic_shapes() {
        let msgs = sample_msgs();
        let tools = sample_tools();
        let body = anthropic_body("claude-sonnet-4-6", &msgs, &tools);
        assert_eq!(body["system"], "You are Voxly.");
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][1]["content"][0]["type"], "tool_use");
        assert_eq!(body["messages"][1]["content"][0]["input"]["element_id"], 3);
        assert_eq!(body["messages"][1]["content"][1]["name"], "scroll");
        // два результата инструментов подряд и скриншот — в одном user-сообщении
        assert_eq!(body["messages"][2]["role"], "user");
        let u = body["messages"][2]["content"].as_array().unwrap();
        assert_eq!(u.len(), 4);
        assert_eq!(u[1]["tool_use_id"], "call_2");
        assert_eq!(u[2]["type"], "text");
        assert_eq!(u[3]["type"], "image");
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
        assert!(!body.to_string().contains("tool_choice"));

        let reply = anthropic_parse(&json!({"content": [{"type": "text", "text": "Opening."}, {"type": "tool_use", "id": "toolu_1", "name": "click", "input": {"x": 10, "y": 20}}], "usage": {"input_tokens": 10, "output_tokens": 5}})).unwrap();
        assert_eq!(reply.text, "Opening.");
        assert_eq!(reply.tool_calls[0].args, "{\"x\":10,\"y\":20}");
        assert_eq!(reply.usage, 15);
    }

    #[test]
    fn gemini_shapes() {
        let mut msgs = sample_msgs();
        msgs[2].tool_calls[0].signature = Some("sig-1".into());
        let tools = sample_tools();
        let body = gemini_body(&msgs, &tools);
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "You are Voxly.");
        assert_eq!(body["contents"][1]["role"], "model");
        assert_eq!(body["contents"][1]["parts"][0]["functionCall"]["name"], "click");
        assert_eq!(body["contents"][1]["parts"][0]["thoughtSignature"], "sig-1");
        assert_eq!(body["contents"][1]["parts"][1]["functionCall"]["name"], "scroll");
        // два functionResponse и скриншот подряд — в одном user-сообщении
        assert_eq!(body["contents"][2]["role"], "user");
        let p = body["contents"][2]["parts"].as_array().unwrap();
        assert_eq!(p.len(), 4);
        assert_eq!(p[1]["functionResponse"]["name"], "scroll");
        assert_eq!(p[2]["text"], "Screenshot of the screen:");
        assert_eq!(p[3]["inlineData"]["mimeType"], "image/jpeg");
        let decls = body["tools"][0]["functionDeclarations"].as_array().unwrap();
        assert!(decls[0].get("parameters").is_some());
        assert!(decls[1].get("parameters").is_none(), "empty schema omitted for Gemini");

        let reply = gemini_parse(&json!({"candidates": [{"content": {"parts": [{"text": "Done."}, {"functionCall": {"name": "scroll", "args": {"direction": "down"}}, "thoughtSignature": "sig-2"}]}}], "usageMetadata": {"totalTokenCount": 77}})).unwrap();
        assert_eq!(reply.text, "Done.");
        assert_eq!(reply.tool_calls[0].name, "scroll");
        assert_eq!(reply.tool_calls[0].args, "{\"direction\":\"down\"}");
        assert_eq!(reply.tool_calls[0].signature.as_deref(), Some("sig-2"));
        assert_eq!(reply.usage, 77);
    }

    #[test]
    fn errors() {
        assert_eq!(err_message("openai", 401, r#"{"error":{"message":"Incorrect API key"}}"#), "Invalid OpenAI API key");
        assert_eq!(err_message("gemini", 429, r#"{"error":{"message":"quota"}}"#), "Gemini rate limit: quota");
        assert_eq!(err_message("groq", 400, "plain text error"), "Groq 400: plain text error");
    }
}
