use crate::browser::BrowserManager;
use crate::downloader::DownloadManager;
use crate::settings::AppSettings;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::AppHandle;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub role: String, // "user" | "assistant"
    pub content: String,
    #[serde(default)]
    pub tool_trace: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReply {
    pub content: String,
    pub tool_trace: Vec<String>,
    pub provider: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConnectionCheck {
    pub ok: bool,
    pub provider: String,
    pub model: String,
    pub status_text: String,
    pub latency_ms: u64,
    pub models: Vec<String>,
}

const SYSTEM_PROMPT: &str = r#"Kamu adalah Mash Brow AI Copilot — asisten lokal bawaan di dalam browser desktop Mash Brow.
Kamu terhubung secara native ke tab aktif pengguna dan mesin Turbo Downloader (HTTP multi-segment ala IDM + BitTorrent/Magnet).
Jawab ringkas, jelas, dan jujur dalam bahasa pengguna (Indonesia/Inggris mengikuti input).
Gunakan tool yang tersedia kapan pun pengguna meminta membaca isi halaman, mencari link/file di web, mengklik/mengisi elemen, membuka tab, atau mengunduh file/torrent."#;

pub async fn fetch_gemini_models(api_key: &str) -> Result<Vec<String>, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("Gemini API Key masih kosong.".into());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(format!(
            "https://generativelanguage.googleapis.com/v1beta/models?pageSize=100&key={key}"
        ))
        .send()
        .await
        .map_err(|e| format!("Gagal menghubungi Gemini API: {e}"))?;
    let status = resp.status();
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("Gagal membaca daftar model Gemini: {e}"))?;
    if !status.is_success() {
        let msg = body
            .pointer("/error/message")
            .and_then(|v| v.as_str())
            .unwrap_or("API key ditolak oleh Gemini");
        return Err(format!("Gemini ({status}): {msg}"));
    }

    let mut chat_models: Vec<String> = body
        .get("models")
        .and_then(|m| m.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.strip_prefix("models/")?;
                    let supports_gen = item
                        .get("supportedGenerationMethods")
                        .and_then(|v| v.as_array())
                        .map(|ms| ms.iter().any(|m| m.as_str() == Some("generateContent")))
                        .unwrap_or(false);
                    if !supports_gen {
                        return None;
                    }
                    let lower = name.to_ascii_lowercase();
                    // Keep chat/reasoning models cleanly separated from pure TTS/image/music/transcribe endpoints
                    if lower.contains("-tts")
                        || lower.contains("-image")
                        || lower.contains("nano-banana")
                        || lower.contains("lyria")
                        || lower.contains("transcribe")
                    {
                        return None;
                    }
                    Some(name.to_string())
                })
                .collect()
        })
        .unwrap_or_default();

    // Put newest Gemini 4 / 3.x / 2.5 chat models near top for quick selection
    chat_models.sort_by(|a, b| gemini_rank(a).cmp(&gemini_rank(b)).then_with(|| a.cmp(b)));
    Ok(chat_models)
}

fn gemini_rank(id: &str) -> u8 {
    if id.starts_with("gemini-4-") {
        0
    } else if id.starts_with("gemini-3.") || id.starts_with("gemini-3-") {
        1
    } else if id.starts_with("gemini-2.5-") {
        2
    } else if id.starts_with("gemini-") {
        3
    } else if id.starts_with("gemma-") {
        4
    } else {
        5
    }
}

pub async fn test_ai_connection(cfg: &AppSettings) -> Result<AiConnectionCheck, String> {
    let started = std::time::Instant::now();
    match cfg.ai_provider.as_str() {
        "ollama" => {
            let models = fetch_ollama_models(&cfg.ollama_url).await?;
            let model = cfg.ollama_model.trim().to_string();
            let exists = models.iter().any(|m| m == &model);
            let status_text = if models.is_empty() {
                "Ollama terhubung, tetapi belum ada model terpasang".into()
            } else if exists {
                format!("Terhubung ({} model, '{}' siap)", models.len(), model)
            } else {
                format!("Terhubung ({} model tersedia — pilih dari daftar)", models.len())
            };
            Ok(AiConnectionCheck {
                ok: !models.is_empty(),
                provider: "ollama".into(),
                model,
                status_text,
                latency_ms: started.elapsed().as_millis() as u64,
                models,
            })
        }
        "openai" => {
            let models = fetch_openai_models(&cfg.openai_base_url, &cfg.openai_api_key).await?;
            let model = cfg.openai_model.trim().to_string();
            Ok(AiConnectionCheck {
                ok: true,
                provider: "openai".into(),
                model,
                status_text: format!("Endpoint aktif ({} model terdeteksi)", models.len()),
                latency_ms: started.elapsed().as_millis() as u64,
                models,
            })
        }
        _ => {
            let models = fetch_gemini_models(&cfg.gemini_api_key).await?;
            let target_model = if cfg.gemini_model.trim().is_empty() {
                models
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "gemini-2.5-flash".into())
            } else {
                cfg.gemini_model.trim().to_string()
            };

            // Zero-generation-quota verify via countTokens on selected model
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .map_err(|e| e.to_string())?;
            let verify_url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{target_model}:countTokens?key={}",
                cfg.gemini_api_key.trim()
            );
            let verify_res = client
                .post(&verify_url)
                .json(&json!({ "contents": [{ "parts": [{ "text": "ping" }] }] }))
                .send()
                .await;

            let (ok, status_text) = match verify_res {
                Ok(r) if r.status().is_success() => (
                    true,
                    format!("Terhubung & siap ({} model chat, '{}' valid)", models.len(), target_model),
                ),
                Ok(r) => (
                    false,
                    format!(
                        "Key valid ({} model), namun '{}' membalas HTTP {}",
                        models.len(),
                        target_model,
                        r.status()
                    ),
                ),
                Err(e) => (false, format!("Gagal verifikasi model: {e}")),
            };

            Ok(AiConnectionCheck {
                ok,
                provider: "gemini".into(),
                model: target_model,
                status_text,
                latency_ms: started.elapsed().as_millis() as u64,
                models,
            })
        }
    }
}

pub async fn fetch_openai_models(base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
    let base = normalize_openai_base(base_url);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client.get(format!("{base}/models"));
    if !api_key.trim().is_empty() {
        req = req.bearer_auth(api_key.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Tidak dapat menghubungi endpoint {base}/models: {e}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(format!("Endpoint /models merespons HTTP {status}: {txt}"));
    }
    let body: Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut models: Vec<String> = body
        .get("data")
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.get("id").and_then(|id| id.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    models.sort();
    Ok(models)
}

fn normalize_openai_base(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    let trimmed = trimmed
        .strip_suffix("/chat/completions")
        .or_else(|| trimmed.strip_suffix("/responses"))
        .unwrap_or(trimmed);
    if trimmed.is_empty() {
        "https://api.openai.com/v1".to_string()
    } else {
        trimmed.to_string()
    }
}

pub async fn fetch_ollama_models(ollama_url: &str) -> Result<Vec<String>, String> {
    let base = ollama_url.trim_end_matches('/');
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(format!("{base}/api/tags"))
        .send()
        .await
        .map_err(|e| format!("Tidak dapat menghubungi Ollama di {base}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Ollama merespons HTTP {}", resp.status()));
    }
    let body: Value = resp.json().await.map_err(|e| e.to_string())?;
    let models = body
        .get("models")
        .and_then(|m| m.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(models)
}

pub async fn chat_with_tools(
    app: &AppHandle,
    browser: &Arc<BrowserManager>,
    downloads: &Arc<DownloadManager>,
    settings: &Arc<RwLock<AppSettings>>,
    history: Vec<ChatMessage>,
    include_page_context: bool,
) -> Result<AiReply, String> {
    let cfg = settings.read().clone();

    // Optionally prefetch active tab metadata + lightweight summary so the model immediately knows context
    let active_tab_banner = if include_page_context {
        match browser.read_active_page(app, 6000).await {
            Ok(page) => format!(
                "\n[Konteks Tab Aktif]\nJudul: {}\nURL: {}\nCuplikan Teks:\n{}\n",
                page.get("title").and_then(|v| v.as_str()).unwrap_or("-"),
                page.get("url").and_then(|v| v.as_str()).unwrap_or("-"),
                page.get("text").and_then(|v| v.as_str()).unwrap_or("")
            ),
            Err(_) => {
                if let Some(t) = browser.active_tab_info() {
                    format!("\n[Konteks Tab Aktif]\nJudul: {}\nURL: {}\n", t.title, t.url)
                } else {
                    String::new()
                }
            }
        }
    } else {
        String::new()
    };

    let full_system = format!("{SYSTEM_PROMPT}{active_tab_banner}");

    match cfg.ai_provider.as_str() {
        "ollama" => run_ollama_loop(app, browser, downloads, &cfg, &full_system, history).await,
        "openai" => run_openai_loop(app, browser, downloads, &cfg, &full_system, history).await,
        _ => run_gemini_loop(app, browser, downloads, &cfg, &full_system, history).await,
    }
}

async fn run_openai_loop(
    app: &AppHandle,
    browser: &Arc<BrowserManager>,
    downloads: &Arc<DownloadManager>,
    cfg: &AppSettings,
    system_prompt: &str,
    history: Vec<ChatMessage>,
) -> Result<AiReply, String> {
    let api_key = cfg.openai_api_key.trim();
    if api_key.is_empty() {
        return Err(
            "API Key OpenAI-Compatible belum diisi. Tempel key sk-... di Settings -> AI Copilot."
                .into(),
        );
    }

    let base = normalize_openai_base(&cfg.openai_base_url);
    let model = if cfg.openai_model.trim().is_empty() {
        "gpt-4o-mini"
    } else {
        cfg.openai_model.trim()
    };

    if cfg.openai_api_mode == "responses" {
        return run_openai_responses_loop(
            app,
            browser,
            downloads,
            &base,
            api_key,
            model,
            system_prompt,
            history,
        )
        .await;
    }

    let mut messages = vec![json!({ "role": "system", "content": system_prompt })];
    for m in &history {
        messages.push(json!({ "role": m.role, "content": m.content }));
    }

    let openai_tools: Vec<Value> = tool_declarations()
        .into_iter()
        .map(|decl| {
            json!({
                "type": "function",
                "function": decl
            })
        })
        .collect();

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .map_err(|e| e.to_string())?;

    let endpoint = format!("{base}/chat/completions");
    let mut trace = Vec::new();
    let mut use_tools = true;

    for step in 0..5 {
        let mut payload = json!({
            "model": model,
            "messages": messages,
            "temperature": 0.3
        });
        if use_tools {
            payload["tools"] = Value::Array(openai_tools.clone());
            payload["tool_choice"] = json!("auto");
        }

        let mut resp = client
            .post(&endpoint)
            .bearer_auth(api_key)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Gagal menghubungi {endpoint}: {e}"))?;

        let mut status = resp.status();
        let mut raw_text = resp.text().await.unwrap_or_default();

        // Auto-detect endpoints that require OpenAI Responses API (/v1/responses)
        if step == 0
            && cfg.openai_api_mode != "chat_completions"
            && (status.as_u16() == 400 || status.as_u16() == 404 || status.as_u16() == 410)
            && raw_text.to_ascii_lowercase().contains("responses")
        {
            return run_openai_responses_loop(
                app,
                browser,
                downloads,
                &base,
                api_key,
                model,
                system_prompt,
                history,
            )
            .await;
        }

        // Fallback if endpoint/model rejects tool calling on /chat/completions
        if use_tools && status.as_u16() == 400 {
            use_tools = false;
            if let Some(obj) = payload.as_object_mut() {
                obj.remove("tools");
                obj.remove("tool_choice");
            }
            resp = client
                .post(&endpoint)
                .bearer_auth(api_key)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Gagal menghubungi {endpoint}: {e}"))?;
            status = resp.status();
            raw_text = resp.text().await.unwrap_or_default();
        }

        let body: Value = serde_json::from_str(&raw_text)
            .map_err(|e| format!("Gagal mem-parse respons API ({status}): {e} — {raw_text}"))?;

        if !status.is_success() {
            let msg = body
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .or_else(|| body.get("message").and_then(|v| v.as_str()))
                .unwrap_or("Error dari OpenAI-Compatible API");
            return Err(format!("OpenAI-Compatible ({status}): {msg}"));
        }

        let msg = body
            .pointer("/choices/0/message")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let tool_calls = msg
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if tool_calls.is_empty() {
            let content = msg
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("Tidak ada jawaban teks dari model.")
                .to_string();
            return Ok(AiReply {
                content,
                tool_trace: trace,
                provider: "openai".to_string(),
                model: model.to_string(),
            });
        }

        messages.push(msg);

        for tc in tool_calls {
            let call_id = tc.get("id").and_then(|v| v.as_str()).unwrap_or("call_0");
            let name = tc
                .pointer("/function/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args_raw = tc.pointer("/function/arguments");
            let args: Value = match args_raw {
                Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                Some(other) => other.clone(),
                None => json!({}),
            };
            trace.push(format!("{name}({})", compact_args(&args)));
            let result = execute_native_tool(app, browser, downloads, name, &args).await;
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call_id,
                "content": serde_json::to_string(&result).unwrap_or_default()
            }));
        }
    }

    Ok(AiReply {
        content: "Batas langkah otomasi tool tercapai. Silakan lanjutkan instruksi Anda.".into(),
        tool_trace: trace,
        provider: "openai".to_string(),
        model: model.to_string(),
    })
}

/// Full OpenAI Responses API (`/v1/responses`) loop with native Mash Brow function_call support.
async fn run_openai_responses_loop(
    app: &AppHandle,
    browser: &Arc<BrowserManager>,
    downloads: &Arc<DownloadManager>,
    base: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    history: Vec<ChatMessage>,
) -> Result<AiReply, String> {
    let mut input: Vec<Value> = history
        .into_iter()
        .map(|m| {
            json!({
                "role": if m.role == "assistant" { "assistant" } else { "user" },
                "content": m.content
            })
        })
        .collect();

    let response_tools: Vec<Value> = tool_declarations()
        .into_iter()
        .map(|decl| {
            json!({
                "type": "function",
                "name": decl.get("name").cloned().unwrap_or(json!("")),
                "description": decl.get("description").cloned().unwrap_or(json!("")),
                "parameters": decl.get("parameters").cloned().unwrap_or(json!({"type":"object","properties":{}}))
            })
        })
        .collect();

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .map_err(|e| e.to_string())?;

    let endpoint = format!("{base}/responses");
    let mut trace = Vec::new();
    let mut use_tools = true;

    for _step in 0..5 {
        let mut payload = json!({
            "model": model,
            "instructions": system_prompt,
            "input": input
        });
        if use_tools {
            payload["tools"] = Value::Array(response_tools.clone());
        }

        let mut resp = client
            .post(&endpoint)
            .bearer_auth(api_key)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Gagal menghubungi {endpoint}: {e}"))?;

        if use_tools && resp.status().as_u16() == 400 {
            use_tools = false;
            if let Some(obj) = payload.as_object_mut() {
                obj.remove("tools");
            }
            resp = client
                .post(&endpoint)
                .bearer_auth(api_key)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Gagal menghubungi {endpoint}: {e}"))?;
        }

        let status = resp.status();
        let raw_text = resp.text().await.unwrap_or_default();
        let body: Value = serde_json::from_str(&raw_text)
            .map_err(|e| format!("Gagal mem-parse respons /responses ({status}): {e}"))?;

        if !status.is_success() {
            let msg = body
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .or_else(|| body.get("message").and_then(|v| v.as_str()))
                .unwrap_or("Error dari Responses API");
            return Err(format!("Responses API ({status}): {msg}"));
        }

        let (text_out, fn_calls) = extract_responses_output(&body);

        if fn_calls.is_empty() {
            let content = if text_out.trim().is_empty() {
                "Tidak ada jawaban teks dari model.".to_string()
            } else {
                text_out
            };
            return Ok(AiReply {
                content,
                tool_trace: trace,
                provider: "openai-responses".to_string(),
                model: model.to_string(),
            });
        }

        // Feed function calls + outputs back into next /responses turn
        for fc in fn_calls {
            let call_id = fc
                .get("call_id")
                .or_else(|| fc.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("call_0")
                .to_string();
            let name = fc.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let args_str = fc.get("arguments").and_then(|v| v.as_str()).unwrap_or("{}");
            let args: Value = serde_json::from_str(args_str).unwrap_or_else(|_| json!({}));

            input.push(fc.clone());
            trace.push(format!("{name}({})", compact_args(&args)));
            let result = execute_native_tool(app, browser, downloads, &name, &args).await;
            input.push(json!({
                "type": "function_call_output",
                "call_id": call_id,
                "output": serde_json::to_string(&result).unwrap_or_default()
            }));
        }
    }

    Ok(AiReply {
        content: "Batas langkah otomasi tool tercapai. Silakan lanjutkan instruksi Anda.".into(),
        tool_trace: trace,
        provider: "openai-responses".to_string(),
        model: model.to_string(),
    })
}

fn extract_responses_output(body: &Value) -> (String, Vec<Value>) {
    let mut texts: Vec<String> = Vec::new();
    let mut calls: Vec<Value> = Vec::new();

    if let Some(arr) = body.get("output").and_then(|v| v.as_array()) {
        for item in arr {
            match item.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "function_call" => calls.push(item.clone()),
                "message" => {
                    if let Some(content) = item.get("content").and_then(|v| v.as_array()) {
                        for part in content {
                            if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                                texts.push(t.to_string());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if texts.is_empty() {
        if let Some(ot) = body.get("output_text").and_then(|v| v.as_str()) {
            texts.push(ot.to_string());
        }
    }

    (texts.join("\n"), calls)
}

async fn run_gemini_loop(
    app: &AppHandle,
    browser: &Arc<BrowserManager>,
    downloads: &Arc<DownloadManager>,
    cfg: &AppSettings,
    system_prompt: &str,
    history: Vec<ChatMessage>,
) -> Result<AiReply, String> {
    let api_key = cfg.gemini_api_key.trim();
    if api_key.is_empty() {
        return Err(
            "Gemini API Key belum diisi. Buka Settings -> AI Copilot untuk memasukkan API Key atau ganti ke Ollama Lokal."
                .into(),
        );
    }

    let model = if cfg.gemini_model.trim().is_empty() {
        "gemini-2.5-flash"
    } else {
        cfg.gemini_model.trim()
    };

    let mut contents: Vec<Value> = history
        .into_iter()
        .map(|m| {
            let role = if m.role == "assistant" { "model" } else { "user" };
            json!({
                "role": role,
                "parts": [{ "text": m.content }]
            })
        })
        .collect();

    let tools = json!([{
        "functionDeclarations": tool_declarations()
    }]);

    let endpoint = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={api_key}"
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;

    let mut trace = Vec::new();

    for _step in 0..5 {
        let payload = json!({
            "systemInstruction": { "parts": [{ "text": system_prompt }] },
            "contents": contents,
            "tools": tools,
            "generationConfig": { "temperature": 0.3 }
        });

        let resp = client
            .post(&endpoint)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Gagal menghubungi Gemini API: {e}"))?;

        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| format!("Gagal mem-parse respons Gemini: {e}"))?;

        if !status.is_success() {
            let msg = body
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("Error tidak diketahui dari Gemini API");
            return Err(format!("Gemini API ({status}): {msg}"));
        }

        let parts = body
            .pointer("/candidates/0/content/parts")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut fn_calls = Vec::new();
        let mut text_chunks = Vec::new();
        for p in &parts {
            if let Some(fc) = p.get("functionCall") {
                fn_calls.push(fc.clone());
            } else if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                text_chunks.push(t.to_string());
            }
        }

        if fn_calls.is_empty() {
            let reply_text = if text_chunks.is_empty() {
                "Tidak ada jawaban teks dari model.".to_string()
            } else {
                text_chunks.join("\n")
            };
            return Ok(AiReply {
                content: reply_text,
                tool_trace: trace,
                provider: "gemini".to_string(),
                model: model.to_string(),
            });
        }

        // Push model's functionCall turn
        contents.push(json!({ "role": "model", "parts": parts }));

        // Execute every tool natively against Mash Brow
        let mut response_parts = Vec::new();
        for fc in fn_calls {
            let name = fc.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
            trace.push(format!("{name}({})", compact_args(&args)));
            let result = execute_native_tool(app, browser, downloads, name, &args).await;
            response_parts.push(json!({
                "functionResponse": {
                    "name": name,
                    "response": { "result": result }
                }
            }));
        }

        contents.push(json!({ "role": "user", "parts": response_parts }));
    }

    Ok(AiReply {
        content: "Batas langkah otomasi tool tercapai. Silakan lanjutkan instruksi Anda.".into(),
        tool_trace: trace,
        provider: "gemini".to_string(),
        model: model.to_string(),
    })
}

async fn run_ollama_loop(
    app: &AppHandle,
    browser: &Arc<BrowserManager>,
    downloads: &Arc<DownloadManager>,
    cfg: &AppSettings,
    system_prompt: &str,
    history: Vec<ChatMessage>,
) -> Result<AiReply, String> {
    let base = cfg.ollama_url.trim().trim_end_matches('/');
    let model = if cfg.ollama_model.trim().is_empty() {
        "llama3.2"
    } else {
        cfg.ollama_model.trim()
    };

    let mut messages = vec![json!({ "role": "system", "content": system_prompt })];
    for m in history {
        messages.push(json!({ "role": m.role, "content": m.content }));
    }

    let ollama_tools: Vec<Value> = tool_declarations()
        .into_iter()
        .map(|decl| {
            json!({
                "type": "function",
                "function": decl
            })
        })
        .collect();

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;

    let mut trace = Vec::new();

    for _step in 0..5 {
        let mut payload = json!({
            "model": model,
            "messages": messages,
            "stream": false,
            "tools": ollama_tools
        });

        let mut resp = client
            .post(format!("{base}/api/chat"))
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Gagal menghubungi Ollama ({base}): {e}"))?;

        // Fallback if the local Ollama model does not support native tools
        if resp.status().as_u16() == 400 {
            if let Some(obj) = payload.as_object_mut() {
                obj.remove("tools");
            }
            resp = client
                .post(format!("{base}/api/chat"))
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Gagal menghubungi Ollama ({base}): {e}"))?;
        }

        if !resp.status().is_success() {
            let status = resp.status();
            let err_text = resp.text().await.unwrap_or_default();
            return Err(format!("Ollama ({status}): {err_text}"));
        }

        let body: Value = resp.json().await.map_err(|e| e.to_string())?;
        let msg = body.get("message").cloned().unwrap_or_else(|| json!({}));
        let tool_calls = msg
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if tool_calls.is_empty() {
            let content = msg
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("Tidak ada respons dari Ollama.")
                .to_string();
            return Ok(AiReply {
                content,
                tool_trace: trace,
                provider: "ollama".to_string(),
                model: model.to_string(),
            });
        }

        messages.push(msg);

        for tc in tool_calls {
            let name = tc
                .pointer("/function/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args = tc
                .pointer("/function/arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            trace.push(format!("{name}({})", compact_args(&args)));
            let result = execute_native_tool(app, browser, downloads, name, &args).await;
            messages.push(json!({
                "role": "tool",
                "content": serde_json::to_string(&result).unwrap_or_default()
            }));
        }
    }

    Ok(AiReply {
        content: "Batas langkah otomasi tool tercapai.".into(),
        tool_trace: trace,
        provider: "ollama".to_string(),
        model: model.to_string(),
    })
}

fn tool_declarations() -> Vec<Value> {
    vec![
        json!({
            "name": "read_active_page",
            "description": "Baca judul, URL, teks bersih, dan elemen interaktif dari halaman web di tab aktif Mash Brow.",
            "parameters": {
                "type": "object",
                "properties": {
                    "maxChars": { "type": "integer", "description": "Batas karakter teks (default 10000)" }
                }
            }
        }),
        json!({
            "name": "extract_page_links",
            "description": "Ekstrak daftar tautan (link halaman, PDF, ZIP, video, .torrent, magnet:?) dari tab aktif.",
            "parameters": {
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Opsional: kata kunci atau ekstensi, misal pdf, magnet, zip" }
                }
            }
        }),
        json!({
            "name": "navigate_tab",
            "description": "Arahkan tab aktif ke URL tertentu atau pencarian web.",
            "parameters": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "URL tujuan atau query pencarian" }
                },
                "required": ["url"]
            }
        }),
        json!({
            "name": "open_new_tab",
            "description": "Buka tab baru di Mash Brow dengan URL tujuan.",
            "parameters": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "URL untuk tab baru" }
                },
                "required": ["url"]
            }
        }),
        json!({
            "name": "click_element",
            "description": "Klik elemen di tab aktif memakai CSS selector atau teks tombol/link.",
            "parameters": {
                "type": "object",
                "properties": {
                    "selector": { "type": "string", "description": "CSS selector (misal button.submit atau a[href*='download'])" },
                    "text": { "type": "string", "description": "Alternatif: teks yang terlihat pada tombol/tautan" }
                }
            }
        }),
        json!({
            "name": "fill_input",
            "description": "Isi kolom input atau textarea pada halaman aktif memakai CSS selector.",
            "parameters": {
                "type": "object",
                "properties": {
                    "selector": { "type": "string" },
                    "value": { "type": "string" }
                },
                "required": ["selector", "value"]
            }
        }),
        json!({
            "name": "start_download",
            "description": "Unduh file HTTP/HTTPS (multi-segment ala IDM) atau magnet:/.torrent memakai Turbo Downloader Mash Brow.",
            "parameters": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "URL HTTP/HTTPS, link .torrent, atau magnet:?xt=..." },
                    "filename": { "type": "string", "description": "Opsional nama file simpan" }
                },
                "required": ["url"]
            }
        }),
        json!({
            "name": "list_downloads",
            "description": "Lihat status seluruh unduhan aktif/selesai di Turbo Downloader Mash Brow.",
            "parameters": { "type": "object", "properties": {} }
        }),
    ]
}

async fn execute_native_tool(
    app: &AppHandle,
    browser: &Arc<BrowserManager>,
    downloads: &Arc<DownloadManager>,
    name: &str,
    args: &Value,
) -> Value {
    match name {
        "read_active_page" => {
            let max_chars = args
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(10000) as usize;
            match browser.read_active_page(app, max_chars).await {
                Ok(v) => v,
                Err(e) => json!({ "error": e }),
            }
        }
        "extract_page_links" => {
            let filter = args.get("filter").and_then(|v| v.as_str()).unwrap_or("");
            match browser.extract_page_links(app, filter).await {
                Ok(v) => v,
                Err(e) => json!({ "error": e }),
            }
        }
        "navigate_tab" => {
            let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("");
            match browser.navigate_active(app, url) {
                Ok(tab) => json!({ "ok": true, "tab": tab }),
                Err(e) => json!({ "error": e }),
            }
        }
        "open_new_tab" => {
            let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("mash://newtab");
            match browser.create_tab(app, Some(url.to_string()), true) {
                Ok(tab) => json!({ "ok": true, "tab": tab }),
                Err(e) => json!({ "error": e }),
            }
        }
        "click_element" => {
            let selector = args.get("selector").and_then(|v| v.as_str());
            let text = args.get("text").and_then(|v| v.as_str());
            match browser.click_in_active(app, selector, text).await {
                Ok(v) => v,
                Err(e) => json!({ "error": e }),
            }
        }
        "fill_input" => {
            let selector = args.get("selector").and_then(|v| v.as_str()).unwrap_or("");
            let value = args.get("value").and_then(|v| v.as_str()).unwrap_or("");
            match browser.fill_in_active(app, selector, value).await {
                Ok(v) => v,
                Err(e) => json!({ "error": e }),
            }
        }
        "start_download" => {
            let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let filename = args.get("filename").and_then(|v| v.as_str()).map(|s| s.to_string());
            match downloads
                .add_download(url, filename, None, None, Some(app.clone()))
                .await
            {
                Ok(item) => json!({ "ok": true, "download": item }),
                Err(e) => json!({ "error": e }),
            }
        }
        "list_downloads" => serde_json::to_value(downloads.snapshot()).unwrap_or_else(|_| json!({})),
        _ => json!({ "error": format!("Tool tidak dikenal: {name}") }),
    }
}

fn compact_args(args: &Value) -> String {
    let s = serde_json::to_string(args).unwrap_or_default();
    if s.len() > 72 {
        format!("{}...", &s[..72])
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openai_responses_text_and_function_calls() {
        let sample = json!({
            "output": [
                {
                    "type": "message",
                    "content": [{ "type": "output_text", "text": "Halo dari Responses API!" }]
                },
                {
                    "type": "function_call",
                    "call_id": "fc_1",
                    "name": "read_active_page",
                    "arguments": "{\"maxChars\":4000}"
                }
            ]
        });
        let (txt, calls) = extract_responses_output(&sample);
        assert_eq!(txt, "Halo dari Responses API!");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["name"], "read_active_page");
    }
}
