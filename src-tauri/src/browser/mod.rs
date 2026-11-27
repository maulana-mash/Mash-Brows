pub mod adblock;
pub mod webview_hooks;

use crate::browser::adblock::AdBlocker;
use crate::downloader::DownloadManager;
use crate::extensions::ExtensionManager;
use crate::settings::{extensions_dir, webview_profile_dir, AppSettings};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tauri::webview::{NewWindowResponse, ScrollBarStyle, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Rect, Webview, WebviewUrl};
use url::Url;
use uuid::Uuid;

pub const DEFAULT_TOP_INSET: f64 = 84.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: String,
    pub title: String,
    pub url: String,
    pub is_internal: bool,
    pub loading: bool,
    pub sleeping: bool,
    pub blocked_count: u64,
    pub active: bool,
    #[serde(skip)]
    pub last_active_ms: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct ViewportLayout {
    pub top_inset: f64,
    pub right_inset: f64,
    pub hide_content: bool,
}

impl Default for ViewportLayout {
    fn default() -> Self {
        Self {
            top_inset: DEFAULT_TOP_INSET,
            right_inset: 0.0,
            hide_content: false,
        }
    }
}

pub struct BrowserManager {
    tabs: RwLock<Vec<TabInfo>>,
    active_id: RwLock<Option<String>>,
    layout: RwLock<ViewportLayout>,
    pub adblock: Arc<AdBlocker>,
    downloads: Arc<DownloadManager>,
    extensions: Arc<ExtensionManager>,
    settings: Arc<RwLock<AppSettings>>,
}

impl BrowserManager {
    pub fn new(
        adblock: Arc<AdBlocker>,
        downloads: Arc<DownloadManager>,
        extensions: Arc<ExtensionManager>,
        settings: Arc<RwLock<AppSettings>>,
    ) -> Self {
        Self {
            tabs: RwLock::new(Vec::new()),
            active_id: RwLock::new(None),
            layout: RwLock::new(ViewportLayout::default()),
            adblock,
            downloads,
            extensions,
            settings,
        }
    }

    pub fn list_tabs(&self) -> Vec<TabInfo> {
        let active = self.active_id.read().clone();
        self.tabs
            .read()
            .iter()
            .map(|t| {
                let mut cloned = t.clone();
                cloned.active = active.as_deref() == Some(t.id.as_str());
                cloned.blocked_count = self.adblock.tab_count(&t.id);
                cloned
            })
            .collect()
    }

    pub fn active_tab_info(&self) -> Option<TabInfo> {
        self.list_tabs().into_iter().find(|t| t.active)
    }

    pub fn emit_tabs(&self, app: &AppHandle) {
        let _ = app.emit("tabs-updated", self.list_tabs());
    }

    pub fn set_layout(
        &self,
        app: &AppHandle,
        top_inset: Option<f64>,
        right_inset: Option<f64>,
        hide_content: Option<bool>,
    ) {
        {
            let mut l = self.layout.write();
            if let Some(t) = top_inset {
                l.top_inset = t.max(40.0);
            }
            if let Some(r) = right_inset {
                l.right_inset = r.max(0.0);
            }
            if let Some(h) = hide_content {
                l.hide_content = h;
            }
        }
        self.sync_child_tabs_only(app);
    }

    pub fn sync_webviews(&self, app: &AppHandle) {
        let Some(window) = app.get_window("main") else {
            return;
        };
        let scale = window.scale_factor().unwrap_or(1.0);
        let Ok(inner) = window.inner_size() else {
            return;
        };
        let win_w = inner.width as f64 / scale;
        let win_h = inner.height as f64 / scale;

        // Keep chrome shell matched to window on resize / startup
        if let Some(chrome) = app.get_webview("chrome") {
            let _ = chrome.set_bounds(Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(win_w.max(1.0), win_h.max(1.0)).into(),
            });
        }

        self.sync_child_tabs_with_size(app, win_w, win_h);
    }

    fn sync_child_tabs_only(&self, app: &AppHandle) {
        let Some(window) = app.get_window("main") else {
            return;
        };
        let scale = window.scale_factor().unwrap_or(1.0);
        let Ok(inner) = window.inner_size() else {
            return;
        };
        let win_w = inner.width as f64 / scale;
        let win_h = inner.height as f64 / scale;
        self.sync_child_tabs_with_size(app, win_w, win_h);
    }

    fn sync_child_tabs_with_size(&self, app: &AppHandle, win_w: f64, win_h: f64) {
        let layout = *self.layout.read();
        let active_id = self.active_id.read().clone();
        let tabs = self.tabs.read().clone();

        let content_w = (win_w - layout.right_inset).max(120.0);
        let content_h = (win_h - layout.top_inset).max(120.0);

        for tab in tabs {
            if tab.is_internal {
                continue;
            }
            if let Some(wv) = app.get_webview(&tab.id) {
                let should_show =
                    !layout.hide_content && active_id.as_deref() == Some(&tab.id);
                if should_show {
                    let _ = wv.set_bounds(Rect {
                        position: LogicalPosition::new(0.0, layout.top_inset).into(),
                        size: LogicalSize::new(content_w, content_h).into(),
                    });
                    let _ = wv.show();
                } else {
                    let _ = wv.hide();
                }
            }
        }
    }

    pub fn resolve_input_url(&self, input: &str) -> String {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return "mash://newtab".to_string();
        }
        if trimmed.starts_with("mash://")
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("chrome-extension://")
            || trimmed.starts_with("about:")
            || trimmed.starts_with("magnet:")
        {
            return trimmed.to_string();
        }
        // Check if input looks like a domain or localhost:port
        let looks_like_host = !trimmed.contains(' ')
            && (trimmed.starts_with("localhost")
                || trimmed.starts_with("127.0.0.1")
                || trimmed.contains('.'));
        if looks_like_host {
            let scheme = if trimmed.starts_with("localhost") || trimmed.starts_with("127.0.0.1") {
                "http"
            } else {
                "https"
            };
            return format!("{scheme}://{trimmed}");
        }

        // Otherwise build search query URL
        let engine = self.settings.read().search_engine.clone();
        let encoded = urlencoding_query(trimmed);
        match engine.as_str() {
            "duckduckgo" => format!("https://duckduckgo.com/?q={encoded}"),
            "bing" => format!("https://www.bing.com/search?q={encoded}"),
            _ => format!("https://www.google.com/search?q={encoded}"),
        }
    }

    pub fn create_tab(
        self: &Arc<Self>,
        app: &AppHandle,
        raw_url: Option<String>,
        activate: bool,
    ) -> Result<TabInfo, String> {
        let resolved = match raw_url {
            Some(u) if !u.trim().is_empty() => self.resolve_input_url(&u),
            _ => "mash://newtab".to_string(),
        };

        // Intercept magnet: links into IDM-style confirmation prompt
        if resolved.starts_with("magnet:") {
            let prompt = self.downloads.create_prompt(
                resolved,
                None,
                0,
                Some("application/x-bittorrent".into()),
                None,
                None,
            );
            let _ = app.emit("download-prompt", &prompt);
            return self
                .active_tab_info()
                .ok_or_else(|| "Magnet dikirim ke konfirmasi unduhan".to_string());
        }

        let tab_id = format!(
            "tab-{}",
            Uuid::new_v4().to_string().split('-').next().unwrap_or("0")
        );
        let is_internal = resolved.starts_with("mash://");
        let title = if is_internal {
            internal_page_title(&resolved)
        } else {
            host_or_url(&resolved)
        };

        let info = TabInfo {
            id: tab_id.clone(),
            title,
            url: resolved.clone(),
            is_internal,
            loading: !is_internal,
            sleeping: false,
            blocked_count: 0,
            active: activate,
            last_active_ms: crate::downloader::now_unix_ms(),
        };

        self.tabs.write().push(info.clone());
        if activate || self.active_id.read().is_none() {
            *self.active_id.write() = Some(tab_id.clone());
        }

        if !is_internal {
            self.spawn_child_webview(app, &tab_id, &resolved)?;
        }

        self.sync_webviews(app);
        self.emit_tabs(app);
        Ok(info)
    }

    pub fn navigate_active(self: &Arc<Self>, app: &AppHandle, raw_input: &str) -> Result<TabInfo, String> {
        let Some(active_id) = self.active_id.read().clone() else {
            return self.create_tab(app, Some(raw_input.to_string()), true);
        };
        self.navigate_tab(app, &active_id, raw_input)
    }

    pub fn navigate_tab(
        self: &Arc<Self>,
        app: &AppHandle,
        tab_id: &str,
        raw_input: &str,
    ) -> Result<TabInfo, String> {
        let resolved = self.resolve_input_url(raw_input);

        if resolved.starts_with("magnet:") {
            let prompt = self.downloads.create_prompt(
                resolved,
                None,
                0,
                Some("application/x-bittorrent".into()),
                None,
                None,
            );
            let _ = app.emit("download-prompt", &prompt);
            return self
                .list_tabs()
                .into_iter()
                .find(|t| t.id == tab_id)
                .ok_or_else(|| "Tab tidak ditemukan".into());
        }

        let is_internal = resolved.starts_with("mash://");
        self.adblock.reset_tab(tab_id);
        self.downloads.clear_tab_media(tab_id);

        let updated = {
            let mut tabs = self.tabs.write();
            let tab = tabs
                .iter_mut()
                .find(|t| t.id == tab_id)
                .ok_or_else(|| "Tab tidak ditemukan".to_string())?;
            tab.url = resolved.clone();
            tab.is_internal = is_internal;
            tab.loading = !is_internal;
            tab.title = if is_internal {
                internal_page_title(&resolved)
            } else {
                host_or_url(&resolved)
            };
            tab.clone()
        };

        if is_internal {
            if let Some(wv) = app.get_webview(tab_id) {
                let _ = wv.hide();
            }
        } else if let Some(wv) = app.get_webview(tab_id) {
            let parsed = Url::parse(&resolved).map_err(|e| format!("URL tidak valid: {e}"))?;
            wv.navigate(parsed).map_err(|e| e.to_string())?;
        } else {
            self.spawn_child_webview(app, tab_id, &resolved)?;
        }

        self.sync_webviews(app);
        self.emit_tabs(app);
        Ok(updated)
    }

    pub fn activate_tab(&self, app: &AppHandle, tab_id: &str) -> Result<(), String> {
        let now = crate::downloader::now_unix_ms();
        let was_sleeping = {
            let mut tabs = self.tabs.write();
            let Some(tab) = tabs.iter_mut().find(|t| t.id == tab_id) else {
                return Err("Tab tidak ditemukan".into());
            };
            let s = tab.sleeping;
            tab.sleeping = false;
            tab.last_active_ms = now;
            s
        };
        let prev_active = self.active_id.read().clone();
        *self.active_id.write() = Some(tab_id.to_string());

        // Set previous background tab to LOW memory target when memory saver is active
        if self.settings.read().memory_saver_enabled {
            if let Some(prev_id) = prev_active {
                if prev_id != tab_id {
                    if let Some(prev_wv) = app.get_webview(&prev_id) {
                        webview_hooks::set_memory_usage_low(&prev_wv, true);
                    }
                }
            }
        }

        // Wake target tab if it was suspended
        if let Some(wv) = app.get_webview(tab_id) {
            if was_sleeping {
                webview_hooks::resume_webview(&wv);
            } else {
                webview_hooks::set_memory_usage_low(&wv, false);
            }
        }

        self.sync_webviews(app);
        self.emit_tabs(app);
        Ok(())
    }

    pub fn sleep_tab(&self, app: &AppHandle, tab_id: &str) -> Result<(), String> {
        if self.active_id.read().as_deref() == Some(tab_id) {
            return Err("Tidak dapat menidurkan tab yang sedang aktif.".into());
        }
        {
            let mut tabs = self.tabs.write();
            let Some(tab) = tabs.iter_mut().find(|t| t.id == tab_id) else {
                return Err("Tab tidak ditemukan".into());
            };
            if tab.is_internal || tab.sleeping {
                return Ok(());
            }
            tab.sleeping = true;
        }
        if let Some(wv) = app.get_webview(tab_id) {
            let _ = wv.hide();
            webview_hooks::suspend_webview(&wv);
        }
        self.emit_tabs(app);
        Ok(())
    }

    pub fn sleep_inactive_tabs(&self, app: &AppHandle) -> usize {
        let active = self.active_id.read().clone();
        let to_sleep: Vec<String> = self
            .tabs
            .read()
            .iter()
            .filter(|t| !t.is_internal && !t.sleeping && active.as_deref() != Some(t.id.as_str()))
            .map(|t| t.id.clone())
            .collect();
        let mut count = 0;
        for id in to_sleep {
            if self.sleep_tab(app, &id).is_ok() {
                count += 1;
            }
        }
        count
    }

    /// Background watchdog that automatically suspends idle background tabs to cut RAM/CPU.
    pub fn start_memory_watchdog(self: &Arc<Self>, app: AppHandle) {
        let mgr = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let (enabled, mins) = {
                    let s = mgr.settings.read();
                    (s.memory_saver_enabled, s.tab_sleep_minutes.clamp(1, 60))
                };
                if !enabled {
                    continue;
                }
                let threshold_ms = (mins as u64) * 60_000;
                let now = crate::downloader::now_unix_ms();
                let active = mgr.active_id.read().clone();
                let candidates: Vec<String> = mgr
                    .tabs
                    .read()
                    .iter()
                    .filter(|t| {
                        !t.is_internal
                            && !t.sleeping
                            && active.as_deref() != Some(t.id.as_str())
                            && now.saturating_sub(t.last_active_ms) >= threshold_ms
                    })
                    .map(|t| t.id.clone())
                    .collect();

                for id in candidates {
                    let _ = mgr.sleep_tab(&app, &id);
                }
            }
        });
    }

    pub fn close_tab(self: &Arc<Self>, app: &AppHandle, tab_id: &str) -> Result<(), String> {
        if let Some(wv) = app.get_webview(tab_id) {
            let _ = wv.close();
        }
        self.adblock.remove_tab(tab_id);
        self.downloads.clear_tab_media(tab_id);

        let next_active = {
            let mut tabs = self.tabs.write();
            let idx = tabs.iter().position(|t| t.id == tab_id);
            if let Some(i) = idx {
                tabs.remove(i);
            }
            let current_active = self.active_id.read().clone();
            if current_active.as_deref() == Some(tab_id) {
                if tabs.is_empty() {
                    None
                } else {
                    let pick = idx.unwrap_or(0).min(tabs.len() - 1);
                    Some(tabs[pick].id.clone())
                }
            } else {
                current_active
            }
        };

        *self.active_id.write() = next_active.clone();

        // Always keep at least one tab open
        if next_active.is_none() {
            let _ = self.create_tab(app, Some("mash://newtab".into()), true);
            return Ok(());
        }

        self.sync_webviews(app);
        self.emit_tabs(app);
        Ok(())
    }

    pub fn go_back(&self, app: &AppHandle) -> Result<(), String> {
        if let Some(wv) = self.active_external_webview(app) {
            wv.eval("window.history.back()").map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn go_forward(&self, app: &AppHandle) -> Result<(), String> {
        if let Some(wv) = self.active_external_webview(app) {
            wv.eval("window.history.forward()").map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn reload_active(&self, app: &AppHandle) -> Result<(), String> {
        if let Some(wv) = self.active_external_webview(app) {
            wv.reload().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn open_devtools_active(&self, app: &AppHandle) {
        if let Some(wv) = self.active_external_webview(app) {
            wv.open_devtools();
        } else if let Some(chrome) = app.get_webview("chrome") {
            chrome.open_devtools();
        }
    }

    pub fn hot_load_extension(&self, app: &AppHandle, ext_id: String, ext_path: String) {
        // Load into any live external webview sharing webview_profile_dir()
        if let Some(wv) = self.active_external_webview(app) {
            webview_hooks::load_extension_into_webview(
                &wv,
                ext_id,
                ext_path,
                Arc::clone(&self.extensions),
                app.clone(),
            );
        }
    }

    fn active_external_webview(&self, app: &AppHandle) -> Option<Webview> {
        let active_id = self.active_id.read().clone()?;
        let is_internal = self
            .tabs
            .read()
            .iter()
            .find(|t| t.id == active_id)
            .map(|t| t.is_internal)
            .unwrap_or(true);
        if is_internal {
            return None;
        }
        app.get_webview(&active_id)
    }

    fn spawn_child_webview(
        self: &Arc<Self>,
        app: &AppHandle,
        tab_id: &str,
        url_str: &str,
    ) -> Result<(), String> {
        let window = app
            .get_window("main")
            .ok_or_else(|| "Window utama tidak ditemukan".to_string())?;
        let parsed = Url::parse(url_str).map_err(|e| format!("URL tidak valid: {e}"))?;

        let scale = window.scale_factor().unwrap_or(1.0);
        let inner = window.inner_size().map_err(|e| e.to_string())?;
        let win_w = inner.width as f64 / scale;
        let win_h = inner.height as f64 / scale;
        let layout = *self.layout.read();

        let mgr_for_title = Arc::clone(self);
        let app_for_title = app.clone();
        let tid_for_title = tab_id.to_string();

        let mgr_for_nav = Arc::clone(self);
        let app_for_nav = app.clone();
        let tid_for_nav = tab_id.to_string();
        let dl_for_nav = Arc::clone(&self.downloads);

        let mgr_for_new = Arc::clone(self);
        let app_for_new = app.clone();

        let mut builder = WebviewBuilder::new(tab_id, WebviewUrl::External(parsed))
            .data_directory(webview_profile_dir())
            .browser_extensions_enabled(true)
            .extensions_path(extensions_dir())
            .scroll_bar_style(ScrollBarStyle::FluentOverlay)
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36")
            .on_document_title_changed(move |_wv, title| {
                let mut tabs = mgr_for_title.tabs.write();
                if let Some(t) = tabs.iter_mut().find(|t| t.id == tid_for_title) {
                    if !title.trim().is_empty() {
                        t.title = title;
                    }
                    t.loading = false;
                }
                drop(tabs);
                mgr_for_title.emit_tabs(&app_for_title);
            })
            .on_navigation(move |url| {
                let u = url.as_str().to_string();
                if u.starts_with("magnet:") {
                    let prompt = dl_for_nav.create_prompt(
                        u,
                        None,
                        0,
                        Some("application/x-bittorrent".into()),
                        None,
                        None,
                    );
                    let _ = app_for_nav.emit("download-prompt", &prompt);
                    return false;
                }
                if u.starts_with("http://") || u.starts_with("https://") || u.starts_with("chrome-extension://") {
                    let mut tabs = mgr_for_nav.tabs.write();
                    if let Some(t) = tabs.iter_mut().find(|t| t.id == tid_for_nav) {
                        if t.url != u {
                            mgr_for_nav.adblock.reset_tab(&tid_for_nav);
                            dl_for_nav.clear_tab_media(&tid_for_nav);
                            t.url = u.clone();
                            t.loading = true;
                        }
                    }
                    drop(tabs);
                    mgr_for_nav.emit_tabs(&app_for_nav);
                }
                true
            })
            .on_new_window(move |url, _features| {
                let mgr_c = Arc::clone(&mgr_for_new);
                let app_c = app_for_new.clone();
                let target = url.to_string();
                tauri::async_runtime::spawn(async move {
                    let _ = mgr_c.create_tab(&app_c, Some(target), true);
                });
                NewWindowResponse::Deny
            });

        // Match shared browser args (CDP, Per-Browser Proxy, DoH, Memory flags) with chrome webview
        let browser_args = crate::vpn::build_browser_args(&self.settings.read());
        if let Some(args) = browser_args {
            builder = builder.additional_browser_args(&args);
        }

        let wv = window
            .add_child(
                builder,
                LogicalPosition::new(0.0, layout.top_inset),
                LogicalSize::new(
                    (win_w - layout.right_inset).max(120.0),
                    (win_h - layout.top_inset).max(120.0),
                ),
            )
            .map_err(|e| format!("Gagal membuat WebView2 tab: {e}"))?;

        webview_hooks::attach_tab_hooks(
            &wv,
            tab_id.to_string(),
            app.clone(),
            Arc::clone(&self.adblock),
            Arc::clone(&self.downloads),
            Arc::clone(&self.settings),
        );

        // Ensure any enabled extension missing its runtime webview_id gets synced on external tab creation
        for ext in self.extensions.list() {
            if ext.enabled && ext.webview_id.is_none() {
                webview_hooks::load_extension_into_webview(
                    &wv,
                    ext.id,
                    ext.path,
                    Arc::clone(&self.extensions),
                    app.clone(),
                );
            }
        }

        Ok(())
    }

    // -----------------------------------------------------------------------
    // Native DOM Inspection & Actions (Used by Copilot Side Panel + MCP)
    // -----------------------------------------------------------------------

    pub async fn eval_in_active(&self, app: &AppHandle, js: &str) -> Result<Value, String> {
        let Some(wv) = self.active_external_webview(app) else {
            return Err("Tab aktif adalah halaman internal Mash Brows (bukan halaman web).".into());
        };
        let wrapped = format!(
            "(() => {{ try {{ return {{ ok: true, value: (function(){{ {js} }})() }}; }} catch (e) {{ return {{ ok: false, error: String(e) }}; }} }})()"
        );
        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        let tx_cell = Arc::new(parking_lot::Mutex::new(Some(tx)));

        wv.eval_with_callback(wrapped, move |result_json| {
            if let Some(sender) = tx_cell.lock().take() {
                let _ = sender.send(result_json);
            }
        })
        .map_err(|e| format!("Gagal eksekusi script di tab aktif: {e}"))?;

        let raw = tokio::time::timeout(Duration::from_secs(8), rx)
            .await
            .map_err(|_| "Timeout membaca respons dari halaman web".to_string())?
            .map_err(|_| "Channel evaluasi ditutup".to_string())?;

        serde_json::from_str::<Value>(&raw).or_else(|_| Ok(json!({ "raw": raw })))
    }

    pub async fn read_active_page(&self, app: &AppHandle, max_chars: usize) -> Result<Value, String> {
        let cap = max_chars.clamp(500, 30_000);
        let script = format!(
            r#"
            const text = (document.body?.innerText || '').replace(/\s+\n/g, '\n').trim().slice(0, {cap});
            const interactive = Array.from(document.querySelectorAll('a[href], button, input, textarea, select'))
              .slice(0, 60)
              .map((el, idx) => ({{
                idx,
                tag: el.tagName.toLowerCase(),
                text: (el.innerText || el.getAttribute('aria-label') || el.getAttribute('placeholder') || '').trim().slice(0, 80),
                href: el.getAttribute('href') || undefined,
                type: el.getAttribute('type') || undefined,
                id: el.id || undefined,
                name: el.getAttribute('name') || undefined
              }}));
            return {{
              title: document.title || '',
              url: window.location.href,
              text,
              interactiveCount: interactive.length,
              interactive
            }};
            "#
        );
        let val = self.eval_in_active(app, &script).await?;
        Ok(val.get("value").cloned().unwrap_or(val))
    }

    pub async fn extract_page_links(&self, app: &AppHandle, filter: &str) -> Result<Value, String> {
        let filter_json = serde_json::to_string(&filter.to_ascii_lowercase()).unwrap_or_else(|_| "\"\"".into());
        let script = format!(
            r#"
            const q = {filter_json};
            const seen = new Set();
            const links = [];
            for (const a of document.querySelectorAll('a[href]')) {{
              const href = a.href || a.getAttribute('href') || '';
              if (!href || seen.has(href)) continue;
              const label = (a.innerText || a.getAttribute('title') || a.getAttribute('download') || '').trim().slice(0, 120);
              const hay = (href + ' ' + label).toLowerCase();
              if (!q || hay.includes(q)) {{
                seen.add(href);
                links.push({{ href, label }});
                if (links.length >= 100) break;
              }}
            }}
            return {{ pageUrl: window.location.href, count: links.length, links }};
            "#
        );
        let val = self.eval_in_active(app, &script).await?;
        Ok(val.get("value").cloned().unwrap_or(val))
    }

    pub async fn click_in_active(
        &self,
        app: &AppHandle,
        selector: Option<&str>,
        text: Option<&str>,
    ) -> Result<Value, String> {
        let sel_json = serde_json::to_string(&selector.unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
        let txt_json = serde_json::to_string(&text.unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
        let script = format!(
            r#"
            const sel = {sel_json};
            const txt = {txt_json}.toLowerCase().trim();
            let el = sel ? document.querySelector(sel) : null;
            if (!el && txt) {{
              const all = Array.from(document.querySelectorAll('a, button, [role="button"], input[type="submit"]'));
              el = all.find(n => (n.innerText || n.value || n.getAttribute('aria-label') || '').toLowerCase().includes(txt));
            }}
            if (!el) return {{ clicked: false, reason: 'Elemen tidak ditemukan' }};
            el.scrollIntoView({{ block: 'center' }});
            el.click();
            return {{ clicked: true, tag: el.tagName.toLowerCase(), text: (el.innerText || el.value || '').trim().slice(0, 80) }};
            "#
        );
        let val = self.eval_in_active(app, &script).await?;
        Ok(val.get("value").cloned().unwrap_or(val))
    }

    pub async fn fill_in_active(
        &self,
        app: &AppHandle,
        selector: &str,
        value: &str,
    ) -> Result<Value, String> {
        let sel_json = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into());
        let val_json = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
        let script = format!(
            r#"
            const el = document.querySelector({sel_json});
            if (!el) return {{ filled: false, reason: 'Selector input tidak ditemukan' }};
            el.focus();
            el.value = {val_json};
            el.dispatchEvent(new Event('input', {{ bubbles: true }}));
            el.dispatchEvent(new Event('change', {{ bubbles: true }}));
            return {{ filled: true, selector: {sel_json} }};
            "#
        );
        let val = self.eval_in_active(app, &script).await?;
        Ok(val.get("value").cloned().unwrap_or(val))
    }
}

fn internal_page_title(url: &str) -> String {
    match url {
        "mash://downloads" => "Downloads".into(),
        "mash://extensions" => "Extensions".into(),
        "mash://settings" => "Settings".into(),
        _ => "New Tab".into(),
    }
}

fn host_or_url(raw: &str) -> String {
    Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.trim_start_matches("www.").to_string()))
        .unwrap_or_else(|| raw.to_string())
}

fn urlencoding_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}
