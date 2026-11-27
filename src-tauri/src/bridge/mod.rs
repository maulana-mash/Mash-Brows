use crate::browser::BrowserManager;
use crate::downloader::DownloadManager;
use crate::settings::AppSettings;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use parking_lot::{Mutex, RwLock};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tauri::AppHandle;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct BridgeState {
    app: AppHandle,
    browser: Arc<BrowserManager>,
    downloads: Arc<DownloadManager>,
    settings: Arc<RwLock<AppSettings>>,
}

pub struct AgentBridge {
    shutdown_token: Mutex<Option<CancellationToken>>,
    running_port: Mutex<Option<u16>>,
}

impl AgentBridge {
    pub fn new() -> Self {
        Self {
            shutdown_token: Mutex::new(None),
            running_port: Mutex::new(None),
        }
    }

    pub fn is_running(&self) -> Option<u16> {
        *self.running_port.lock()
    }

    /// Synchronize local bridge HTTP server with `settings.agent_bridge_enabled`.
    /// Strictly bound to 127.0.0.1 with bearer-token auth.
    pub fn sync_with_settings(
        &self,
        app: AppHandle,
        browser: Arc<BrowserManager>,
        downloads: Arc<DownloadManager>,
        settings: Arc<RwLock<AppSettings>>,
    ) {
        let (enabled, port) = {
            let s = settings.read();
            (s.agent_bridge_enabled, s.agent_bridge_port)
        };

        let current_port = *self.running_port.lock();
        if !enabled {
            if let Some(tok) = self.shutdown_token.lock().take() {
                tok.cancel();
            }
            *self.running_port.lock() = None;
            return;
        }

        if current_port == Some(port) {
            return;
        }

        // Restart on new port
        if let Some(tok) = self.shutdown_token.lock().take() {
            tok.cancel();
        }

        let token = CancellationToken::new();
        *self.shutdown_token.lock() = Some(token.clone());
        *self.running_port.lock() = Some(port);

        let state = BridgeState {
            app,
            browser,
            downloads,
            settings,
        };

        tauri::async_runtime::spawn(async move {
            let router = Router::new()
                .route("/health", get(handle_health))
                .route("/tabs", get(handle_list_tabs))
                .route("/tabs/open", post(handle_open_tab))
                .route("/tabs/navigate", post(handle_navigate))
                .route("/tabs/activate", post(handle_activate_tab))
                .route("/tabs/close", post(handle_close_tab))
                .route("/page/read", post(handle_read_page))
                .route("/page/links", post(handle_page_links))
                .route("/page/click", post(handle_click))
                .route("/page/fill", post(handle_fill))
                .route("/page/eval", post(handle_eval))
                .route("/downloads", get(handle_list_downloads))
                .route("/downloads/start", post(handle_start_download))
                .with_state(state);

            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            if let Ok(listener) = tokio::net::TcpListener::bind(addr).await {
                let _ = axum::serve(listener, router)
                    .with_graceful_shutdown(async move {
                        token.cancelled().await;
                    })
                    .await;
            }
        });
    }
}

fn check_auth(headers: &HeaderMap, settings: &Arc<RwLock<AppSettings>>) -> Result<(), StatusCode> {
    let expected = settings.read().agent_bridge_token.clone();
    let got = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("");
    if !expected.is_empty() && got == expected {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

async fn handle_health(
    State(st): State<BridgeState>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    Ok(Json(json!({
        "ok": true,
        "app": "Mash Brow",
        "version": "0.1.0",
        "tabs": st.browser.list_tabs().len()
    })))
}

async fn handle_list_tabs(
    State(st): State<BridgeState>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    Ok(Json(json!({ "tabs": st.browser.list_tabs() })))
}

#[derive(Deserialize)]
struct UrlPayload {
    url: String,
    #[serde(default = "default_true")]
    activate: bool,
}
fn default_true() -> bool {
    true
}

async fn handle_open_tab(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<UrlPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st.browser.create_tab(&st.app, Some(body.url), body.activate) {
        Ok(tab) => Ok(Json(json!({ "ok": true, "tab": tab }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e }))),
    }
}

#[derive(Deserialize)]
struct NavPayload {
    url: String,
}

async fn handle_navigate(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<NavPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st.browser.navigate_active(&st.app, &body.url) {
        Ok(tab) => Ok(Json(json!({ "ok": true, "tab": tab }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e }))),
    }
}

#[derive(Deserialize)]
struct TabIdPayload {
    tab_id: String,
}

async fn handle_activate_tab(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<TabIdPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st.browser.activate_tab(&st.app, &body.tab_id) {
        Ok(()) => Ok(Json(json!({ "ok": true }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e }))),
    }
}

async fn handle_close_tab(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<TabIdPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st.browser.close_tab(&st.app, &body.tab_id) {
        Ok(()) => Ok(Json(json!({ "ok": true }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e }))),
    }
}

#[derive(Deserialize, Default)]
struct ReadPagePayload {
    #[serde(default = "default_max_chars")]
    max_chars: usize,
}
fn default_max_chars() -> usize {
    12000
}

async fn handle_read_page(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<ReadPagePayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st.browser.read_active_page(&st.app, body.max_chars).await {
        Ok(v) => Ok(Json(v)),
        Err(e) => Ok(Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize, Default)]
struct LinksPayload {
    #[serde(default)]
    filter: String,
}

async fn handle_page_links(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<LinksPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st.browser.extract_page_links(&st.app, &body.filter).await {
        Ok(v) => Ok(Json(v)),
        Err(e) => Ok(Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct ClickPayload {
    selector: Option<String>,
    text: Option<String>,
}

async fn handle_click(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<ClickPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st
        .browser
        .click_in_active(&st.app, body.selector.as_deref(), body.text.as_deref())
        .await
    {
        Ok(v) => Ok(Json(v)),
        Err(e) => Ok(Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct FillPayload {
    selector: String,
    value: String,
}

async fn handle_fill(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<FillPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st
        .browser
        .fill_in_active(&st.app, &body.selector, &body.value)
        .await
    {
        Ok(v) => Ok(Json(v)),
        Err(e) => Ok(Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct EvalPayload {
    script: String,
}

async fn handle_eval(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<EvalPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st.browser.eval_in_active(&st.app, &body.script).await {
        Ok(v) => Ok(Json(v)),
        Err(e) => Ok(Json(json!({ "error": e }))),
    }
}

async fn handle_list_downloads(
    State(st): State<BridgeState>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    Ok(Json(
        serde_json::to_value(st.downloads.snapshot()).unwrap_or_else(|_| json!({})),
    ))
}

#[derive(Deserialize)]
struct DownloadPayload {
    url: String,
    filename: Option<String>,
}

async fn handle_start_download(
    State(st): State<BridgeState>,
    headers: HeaderMap,
    Json(body): Json<DownloadPayload>,
) -> Result<Json<Value>, StatusCode> {
    check_auth(&headers, &st.settings)?;
    match st
        .downloads
        .add_download(body.url, body.filename, None, None, Some(st.app.clone()))
        .await
    {
        Ok(item) => Ok(Json(json!({ "ok": true, "download": item }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e }))),
    }
}
