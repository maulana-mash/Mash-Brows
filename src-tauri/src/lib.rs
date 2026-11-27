mod ai;
mod bridge;
mod browser;
mod downloader;
mod extensions;
mod settings;
mod vpn;

use ai::{AiConnectionCheck, AiReply, ChatMessage};
use bridge::AgentBridge;
use browser::adblock::AdBlocker;
use browser::{BrowserManager, TabInfo};
use downloader::{
    DetectedMediaItem, DownloadItem, DownloadManager, DownloadPromptView, DownloadsSnapshot,
};
use extensions::{ExtensionInfo, ExtensionManager};
use parking_lot::RwLock;
use settings::{data_dir, load_settings, save_settings, AppSettings};
use std::path::Path;
use std::sync::Arc;
use tauri::webview::{ScrollBarStyle, WebviewBuilder};
use tauri::window::WindowBuilder;
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, State, WebviewUrl, WindowEvent};
use vpn::{PublicIpInfo, VpnStatus, WireGuardProfile};

pub struct AppState {
    pub settings: Arc<RwLock<AppSettings>>,
    pub adblock: Arc<AdBlocker>,
    pub downloads: Arc<DownloadManager>,
    pub extensions: Arc<ExtensionManager>,
    pub browser: Arc<BrowserManager>,
    pub bridge: Arc<AgentBridge>,
}

// ---------------------------------------------------------------------------
// Tab & Navigation Commands
// ---------------------------------------------------------------------------

#[tauri::command]
fn list_tabs(state: State<'_, AppState>) -> Vec<TabInfo> {
    state.browser.list_tabs()
}

#[tauri::command]
async fn create_tab(
    app: AppHandle,
    state: State<'_, AppState>,
    url: Option<String>,
    activate: Option<bool>,
) -> Result<TabInfo, String> {
    state.browser.create_tab(&app, url, activate.unwrap_or(true))
}

#[tauri::command]
async fn navigate_tab(
    app: AppHandle,
    state: State<'_, AppState>,
    tab_id: Option<String>,
    input: String,
) -> Result<TabInfo, String> {
    match tab_id {
        Some(id) => state.browser.navigate_tab(&app, &id, &input),
        None => state.browser.navigate_active(&app, &input),
    }
}

#[tauri::command]
fn activate_tab(app: AppHandle, state: State<'_, AppState>, tab_id: String) -> Result<(), String> {
    state.browser.activate_tab(&app, &tab_id)
}

#[tauri::command]
fn close_tab(app: AppHandle, state: State<'_, AppState>, tab_id: String) -> Result<(), String> {
    state.browser.close_tab(&app, &tab_id)
}

#[tauri::command]
fn sleep_tab(app: AppHandle, state: State<'_, AppState>, tab_id: String) -> Result<(), String> {
    state.browser.sleep_tab(&app, &tab_id)
}

#[tauri::command]
fn sleep_inactive_tabs(app: AppHandle, state: State<'_, AppState>) -> usize {
    state.browser.sleep_inactive_tabs(&app)
}

// ---------------------------------------------------------------------------
// VPN, WireGuard & Encrypted DNS Commands
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_vpn_status(state: State<'_, AppState>) -> VpnStatus {
    vpn::build_status(&state.settings)
}

#[tauri::command]
fn import_wg_profile(state: State<'_, AppState>, path: String) -> Result<WireGuardProfile, String> {
    let profile = vpn::import_wg_profile(&path)?;
    let _ = &state.settings;
    Ok(profile)
}

#[tauri::command]
fn remove_wg_profile(state: State<'_, AppState>, name: String) -> Result<(), String> {
    vpn::remove_wg_profile(&name)?;
    let mut s = state.settings.write();
    if s.active_wg_tunnel.as_deref() == Some(name.as_str()) {
        s.active_wg_tunnel = None;
        let _ = save_settings(&s);
    }
    Ok(())
}

#[tauri::command]
async fn connect_wg_tunnel(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<VpnStatus, String> {
    let connected = tokio::task::spawn_blocking(move || vpn::connect_wg_tunnel(&name))
        .await
        .map_err(|e| e.to_string())??;
    {
        let mut s = state.settings.write();
        s.vpn_mode = "wireguard".to_string();
        s.active_wg_tunnel = Some(connected);
        save_settings(&s)?;
    }
    let _ = app.emit("settings-updated", state.settings.read().clone());
    Ok(vpn::build_status(&state.settings))
}

#[tauri::command]
async fn disconnect_wg_tunnel(
    app: AppHandle,
    state: State<'_, AppState>,
    name: Option<String>,
) -> Result<VpnStatus, String> {
    let target = name
        .or_else(|| state.settings.read().active_wg_tunnel.clone())
        .ok_or_else(|| "Tidak ada tunnel WireGuard aktif.".to_string())?;
    tokio::task::spawn_blocking(move || vpn::disconnect_wg_tunnel(&target))
        .await
        .map_err(|e| e.to_string())??;
    {
        let mut s = state.settings.write();
        s.active_wg_tunnel = None;
        if s.vpn_mode == "wireguard" {
            s.vpn_mode = "off".to_string();
        }
        save_settings(&s)?;
    }
    let _ = app.emit("settings-updated", state.settings.read().clone());
    Ok(vpn::build_status(&state.settings))
}

#[tauri::command]
async fn check_public_ip(state: State<'_, AppState>) -> Result<PublicIpInfo, String> {
    vpn::check_public_ip(&state.settings).await
}

#[tauri::command]
fn go_back(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.browser.go_back(&app)
}

#[tauri::command]
fn go_forward(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.browser.go_forward(&app)
}

#[tauri::command]
fn reload_tab(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.browser.reload_active(&app)
}

#[tauri::command]
fn open_devtools(app: AppHandle, state: State<'_, AppState>) {
    state.browser.open_devtools_active(&app);
}

#[tauri::command]
fn set_viewport_layout(
    app: AppHandle,
    state: State<'_, AppState>,
    top_inset: Option<f64>,
    right_inset: Option<f64>,
    hide_content: Option<bool>,
) {
    state
        .browser
        .set_layout(&app, top_inset, right_inset, hide_content);
}

// ---------------------------------------------------------------------------
// AdBlocker Commands
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_adblock_status(state: State<'_, AppState>) -> serde_json::Value {
    let active_url = state
        .browser
        .active_tab_info()
        .map(|t| t.url)
        .unwrap_or_default();
    serde_json::json!({
        "enabled": state.adblock.is_enabled(),
        "totalBlocked": state.adblock.total_blocked(),
        "activeWhitelisted": state.adblock.is_whitelisted(&active_url),
        "activeHost": browser::adblock::extract_host(&active_url),
    })
}

#[tauri::command]
fn toggle_site_whitelist(
    app: AppHandle,
    state: State<'_, AppState>,
    host: String,
) -> Result<bool, String> {
    let (now_wl, list) = state.adblock.toggle_whitelist(&host);
    {
        let mut s = state.settings.write();
        s.adblock_whitelist = list;
        save_settings(&s)?;
    }
    let _ = app.emit("settings-updated", state.settings.read().clone());
    Ok(now_wl)
}

// ---------------------------------------------------------------------------
// Turbo Downloader Commands (HTTP Dynamic Segmentation + BitTorrent/Magnet)
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_downloads(state: State<'_, AppState>) -> DownloadsSnapshot {
    state.downloads.snapshot()
}

#[tauri::command]
async fn start_download(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    filename: Option<String>,
) -> Result<DownloadItem, String> {
    state
        .downloads
        .add_download(url, filename, None, None, Some(app))
        .await
}

#[tauri::command]
async fn confirm_download(
    app: AppHandle,
    state: State<'_, AppState>,
    prompt_id: String,
    filename: Option<String>,
    save_dir: Option<String>,
    max_segments: Option<u8>,
) -> Result<DownloadItem, String> {
    state
        .downloads
        .confirm_prompt(&prompt_id, filename, save_dir, max_segments, Some(app))
        .await
}

#[tauri::command]
fn cancel_download_prompt(state: State<'_, AppState>, prompt_id: String) {
    state.downloads.cancel_prompt(&prompt_id);
}

#[tauri::command]
fn get_detected_media(state: State<'_, AppState>, tab_id: Option<String>) -> Vec<DetectedMediaItem> {
    let tid = tab_id.or_else(|| state.browser.active_tab_info().map(|t| t.id));
    match tid {
        Some(id) => state.downloads.get_tab_media(&id),
        None => Vec::new(),
    }
}

#[tauri::command]
fn prompt_media_download(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    filename: Option<String>,
    size_bytes: Option<u64>,
    mime: Option<String>,
    referer: Option<String>,
) -> DownloadPromptView {
    let view = state.downloads.create_prompt(
        url,
        filename,
        size_bytes.unwrap_or(0),
        mime,
        referer,
        None,
    );
    let _ = app.emit("download-prompt", &view);
    view
}

#[tauri::command]
async fn pause_download(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state.downloads.pause(&id, Some(app)).await
}

#[tauri::command]
async fn resume_download(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state.downloads.resume(&id, Some(app)).await
}

#[tauri::command]
async fn remove_download(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    delete_files: Option<bool>,
) -> Result<(), String> {
    state
        .downloads
        .remove(&id, delete_files.unwrap_or(false), Some(app))
        .await
}

#[tauri::command]
fn reveal_in_explorer(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    #[cfg(windows)]
    {
        if p.is_file() {
            std::process::Command::new("explorer")
                .args(["/select,", &path])
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            let dir = if p.is_dir() {
                path
            } else {
                p.parent()
                    .map(|d| d.to_string_lossy().into_owned())
                    .unwrap_or(path)
            };
            std::process::Command::new("explorer")
                .arg(dir)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
async fn pick_folder(
    title: Option<String>,
    initial_dir: Option<String>,
) -> Result<Option<String>, String> {
    let mut dlg = rfd::AsyncFileDialog::new();
    if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
        dlg = dlg.set_title(t);
    }
    if let Some(dir) = initial_dir.filter(|s| !s.trim().is_empty()) {
        let p = Path::new(&dir);
        if p.is_dir() {
            dlg = dlg.set_directory(p);
        }
    }
    Ok(dlg
        .pick_folder()
        .await
        .map(|h| h.path().to_string_lossy().into_owned()))
}

#[tauri::command]
async fn pick_file(
    title: Option<String>,
    filter_name: Option<String>,
    extensions: Option<Vec<String>>,
    initial_dir: Option<String>,
) -> Result<Option<String>, String> {
    let mut dlg = rfd::AsyncFileDialog::new();
    if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
        dlg = dlg.set_title(t);
    }
    if let Some(exts) = extensions.filter(|v| !v.is_empty()) {
        let label = filter_name.unwrap_or_else(|| "Files".to_string());
        let refs: Vec<&str> = exts.iter().map(|s| s.as_str()).collect();
        dlg = dlg.add_filter(label, &refs);
    }
    if let Some(dir) = initial_dir.filter(|s| !s.trim().is_empty()) {
        let p = Path::new(&dir);
        if p.is_dir() {
            dlg = dlg.set_directory(p);
        }
    }
    Ok(dlg
        .pick_file()
        .await
        .map(|h| h.path().to_string_lossy().into_owned()))
}

// ---------------------------------------------------------------------------
// Chrome Extensions Commands (.crx / .zip / Unpacked Folder / Chrome Profile)
// ---------------------------------------------------------------------------

#[tauri::command]
fn list_extensions(state: State<'_, AppState>) -> Vec<ExtensionInfo> {
    state.extensions.list()
}

#[tauri::command]
fn list_chrome_profiles() -> Vec<extensions::ChromeProfileSummary> {
    extensions::list_chrome_profiles()
}

#[tauri::command]
async fn import_chrome_profile_extensions(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_dir: String,
) -> Result<extensions::ChromeImportReport, String> {
    let ext_mgr = Arc::clone(&state.extensions);
    let report = tokio::task::spawn_blocking(move || ext_mgr.import_chrome_profile(&profile_dir))
        .await
        .map_err(|e| format!("Task impor terhenti: {e}"))??;

    for ext in &report.imported {
        state
            .browser
            .hot_load_extension(&app, ext.id.clone(), ext.path.clone());
    }
    let _ = app.emit("extensions-updated", state.extensions.list());
    Ok(report)
}

#[tauri::command]
fn install_extension(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<ExtensionInfo, String> {
    let info = state.extensions.install_from_path(&path)?;
    state
        .browser
        .hot_load_extension(&app, info.id.clone(), info.path.clone());
    let _ = app.emit("extensions-updated", state.extensions.list());
    Ok(info)
}

#[tauri::command]
fn toggle_extension(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<ExtensionInfo, String> {
    let info = state.extensions.set_enabled(&id, enabled)?;
    if enabled {
        state
            .browser
            .hot_load_extension(&app, info.id.clone(), info.path.clone());
    }
    let _ = app.emit("extensions-updated", state.extensions.list());
    Ok(info)
}

#[tauri::command]
fn remove_extension(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let _ = state.extensions.remove(&id)?;
    let _ = app.emit("extensions-updated", state.extensions.list());
    Ok(())
}

#[tauri::command]
async fn open_extension_popup(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<TabInfo, String> {
    let ext = state
        .extensions
        .list()
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| "Ekstensi tidak ditemukan".to_string())?;
    let wv_id = ext.webview_id.ok_or_else(|| {
        "ID runtime WebView2 belum tersedia (coba restart Mash Brow atau buka 1 tab web dulu)".to_string()
    })?;
    let popup = ext
        .popup_path
        .unwrap_or_else(|| "popup.html".to_string());
    let url = format!("chrome-extension://{}/{}", wv_id, popup.trim_start_matches('/'));
    state.browser.create_tab(&app, Some(url), true)
}

// ---------------------------------------------------------------------------
// Native AI Copilot & Ollama Commands
// ---------------------------------------------------------------------------

#[tauri::command]
async fn ai_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    history: Vec<ChatMessage>,
    include_page_context: Option<bool>,
) -> Result<AiReply, String> {
    ai::chat_with_tools(
        &app,
        &state.browser,
        &state.downloads,
        &state.settings,
        history,
        include_page_context.unwrap_or(true),
    )
    .await
}

#[tauri::command]
async fn list_gemini_models(
    state: State<'_, AppState>,
    api_key: Option<String>,
) -> Result<Vec<String>, String> {
    let key = api_key.unwrap_or_else(|| state.settings.read().gemini_api_key.clone());
    let models = ai::fetch_gemini_models(&key).await?;
    {
        let mut s = state.settings.write();
        s.cached_gemini_models = models.clone();
        let _ = save_settings(&s);
    }
    Ok(models)
}

#[tauri::command]
async fn test_ai_connection(
    state: State<'_, AppState>,
    override_settings: Option<AppSettings>,
) -> Result<AiConnectionCheck, String> {
    let cfg = override_settings.unwrap_or_else(|| state.settings.read().clone());
    let res = ai::test_ai_connection(&cfg).await?;
    {
        let mut s = state.settings.write();
        match res.provider.as_str() {
            "gemini" if !res.models.is_empty() => s.cached_gemini_models = res.models.clone(),
            "openai" if !res.models.is_empty() => s.cached_openai_models = res.models.clone(),
            "ollama" if !res.models.is_empty() => s.cached_ollama_models = res.models.clone(),
            _ => {}
        }
        let _ = save_settings(&s);
    }
    Ok(res)
}

#[tauri::command]
async fn list_ollama_models(state: State<'_, AppState>, url: Option<String>) -> Result<Vec<String>, String> {
    let endpoint = url.unwrap_or_else(|| state.settings.read().ollama_url.clone());
    let models = ai::fetch_ollama_models(&endpoint).await?;
    {
        let mut s = state.settings.write();
        s.cached_ollama_models = models.clone();
        let _ = save_settings(&s);
    }
    Ok(models)
}

#[tauri::command]
async fn list_openai_models(
    state: State<'_, AppState>,
    base_url: Option<String>,
    api_key: Option<String>,
) -> Result<Vec<String>, String> {
    let (def_url, def_key) = {
        let s = state.settings.read();
        (s.openai_base_url.clone(), s.openai_api_key.clone())
    };
    let models = ai::fetch_openai_models(
        base_url.as_deref().unwrap_or(&def_url),
        api_key.as_deref().unwrap_or(&def_key),
    )
    .await?;
    {
        let mut s = state.settings.write();
        s.cached_openai_models = models.clone();
        let _ = save_settings(&s);
    }
    Ok(models)
}

// ---------------------------------------------------------------------------
// Settings & Agent Bridge Commands
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.settings.read().clone()
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    next: AppSettings,
) -> Result<AppSettings, String> {
    let mut sanitized = next;
    sanitized.max_http_segments = sanitized.max_http_segments.clamp(1, 16);
    if sanitized.agent_bridge_token.trim().is_empty() {
        sanitized.agent_bridge_token = state.settings.read().agent_bridge_token.clone();
    }
    save_settings(&sanitized)?;
    state.adblock.set_enabled(sanitized.adblock_enabled);
    state.adblock.set_whitelist(&sanitized.adblock_whitelist);
    *state.settings.write() = sanitized.clone();

    state.bridge.sync_with_settings(
        app.clone(),
        Arc::clone(&state.browser),
        Arc::clone(&state.downloads),
        Arc::clone(&state.settings),
    );
    let _ = app.emit("settings-updated", &sanitized);
    Ok(sanitized)
}

#[tauri::command]
fn get_bridge_info(state: State<'_, AppState>) -> serde_json::Value {
    let s = state.settings.read();
    serde_json::json!({
        "enabled": s.agent_bridge_enabled,
        "runningPort": state.bridge.is_running(),
        "port": s.agent_bridge_port,
        "token": s.agent_bridge_token,
        "cdpEnabled": s.cdp_enabled,
        "cdpPort": s.cdp_port,
        "mcpServerHint": "node <project>/mcp-server/mashbrow-mcp.mjs"
    })
}

// ---------------------------------------------------------------------------
// Application Bootstrap
// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let initial_settings = load_settings();
    let settings = Arc::new(RwLock::new(initial_settings.clone()));
    let adblock = Arc::new(AdBlocker::new(
        initial_settings.adblock_enabled,
        &initial_settings.adblock_whitelist,
    ));
    let downloads = Arc::new(DownloadManager::new(Arc::clone(&settings)));
    let extensions = Arc::new(ExtensionManager::new());
    let browser = Arc::new(BrowserManager::new(
        Arc::clone(&adblock),
        Arc::clone(&downloads),
        Arc::clone(&extensions),
        Arc::clone(&settings),
    ));
    let bridge = Arc::new(AgentBridge::new());

    let app_state = AppState {
        settings: Arc::clone(&settings),
        adblock,
        downloads: Arc::clone(&downloads),
        extensions,
        browser: Arc::clone(&browser),
        bridge: Arc::clone(&bridge),
    };

    tauri::Builder::default()
        .manage(app_state)
        .setup(move |app| {
            let handle = app.handle().clone();
            let init_w = 1280.0;
            let init_h = 820.0;

            let main_win = WindowBuilder::new(app, "main")
                .title("Mash Brows")
                .inner_size(init_w, init_h)
                .min_inner_size(760.0, 520.0)
                .decorations(false)
                .visible(true)
                .center()
                .build()?;

            let _ = main_win.show();
            let _ = main_win.set_focus();

            // Sync child webviews on window resize
            let browser_resize = Arc::clone(&browser);
            let handle_resize = handle.clone();
            main_win.on_window_event(move |event| {
                if matches!(event, WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) {
                    browser_resize.sync_webviews(&handle_resize);
                }
            });

            // Create initial Start Tab (mash://newtab) state immediately
            let _ = browser.create_tab(&handle, Some("mash://newtab".into()), true);

            // IMPORTANT: Window::add_child dispatches onto the main thread and blocks on rx.recv().
            // Spawn off the main thread so the Win32 event loop starts cleanly without deadlocking!
            let win_for_child = main_win.clone();
            let startup_args = vpn::build_browser_args(&initial_settings);
            let mem_saver = initial_settings.memory_saver_enabled;
            let browser_init = Arc::clone(&browser);
            let handle_init = handle.clone();
            std::thread::spawn(move || {
                // Dedicated clean WebView2 profile for Mash Brows UI shell:
                // prevents 3rd-party Chrome extension content scripts from injecting into tauri.localhost or settings.
                let ui_profile_dir = data_dir().join("ui-shell-profile");
                let _ = std::fs::create_dir_all(&ui_profile_dir);
                let mut chrome_builder =
                    WebviewBuilder::new("chrome", WebviewUrl::App("index.html".into()))
                        .data_directory(ui_profile_dir)
                        .browser_extensions_enabled(false)
                        .scroll_bar_style(ScrollBarStyle::FluentOverlay);

                if let Some(args) = startup_args {
                    chrome_builder = chrome_builder.additional_browser_args(&args);
                }

                if let Ok(wv) = win_for_child.add_child(
                    chrome_builder,
                    LogicalPosition::new(0.0, 0.0),
                    LogicalSize::new(init_w, init_h),
                ) {
                    if mem_saver {
                        browser::webview_hooks::set_memory_usage_low(&wv, true);
                    }
                    browser_init.sync_webviews(&handle_init);
                }
            });

            // Start live download speed & segment progress emitter
            downloads.start_event_emitter(handle.clone());

            // Start automatic idle-tab RAM saver watchdog
            browser.start_memory_watchdog(handle.clone());

            // Start Local Agent Bridge ONLY if enabled in settings (default: OFF)
            bridge.sync_with_settings(handle, browser, downloads, settings);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_tabs,
            create_tab,
            navigate_tab,
            activate_tab,
            close_tab,
            sleep_tab,
            sleep_inactive_tabs,
            get_vpn_status,
            import_wg_profile,
            remove_wg_profile,
            connect_wg_tunnel,
            disconnect_wg_tunnel,
            check_public_ip,
            go_back,
            go_forward,
            reload_tab,
            open_devtools,
            set_viewport_layout,
            get_adblock_status,
            toggle_site_whitelist,
            get_downloads,
            start_download,
            confirm_download,
            cancel_download_prompt,
            get_detected_media,
            prompt_media_download,
            pause_download,
            resume_download,
            remove_download,
            reveal_in_explorer,
            pick_folder,
            pick_file,
            list_extensions,
            list_chrome_profiles,
            import_chrome_profile_extensions,
            install_extension,
            toggle_extension,
            remove_extension,
            open_extension_popup,
            ai_chat,
            list_gemini_models,
            test_ai_connection,
            list_ollama_models,
            list_openai_models,
            get_settings,
            update_settings,
            get_bridge_info
        ])
        .run(tauri::generate_context!())
        .expect("error while running Mash Brows");
}
