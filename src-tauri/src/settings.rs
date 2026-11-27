use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String, // "system" | "light" | "dark"
    pub search_engine: String, // "google" | "duckduckgo" | "bing"
    pub homepage: String,
    pub download_dir: String,
    pub max_http_segments: u8, // 4..=16
    pub intercept_downloads: bool,
    pub adblock_enabled: bool,
    pub adblock_whitelist: Vec<String>,
    // AI Copilot Side Panel settings
    pub ai_provider: String, // "gemini" | "openai" | "ollama"
    pub gemini_api_key: String,
    pub gemini_model: String,
    #[serde(default = "default_openai_base_url")]
    pub openai_base_url: String,
    #[serde(default)]
    pub openai_api_key: String,
    #[serde(default = "default_openai_model")]
    pub openai_model: String,
    #[serde(default = "default_openai_api_mode")]
    pub openai_api_mode: String, // "auto" | "responses" | "chat_completions"
    pub ollama_url: String,
    pub ollama_model: String,
    #[serde(default)]
    pub cached_gemini_models: Vec<String>,
    #[serde(default)]
    pub cached_openai_models: Vec<String>,
    #[serde(default)]
    pub cached_ollama_models: Vec<String>,
    // Memory Saver & Tab Sleeping
    #[serde(default = "default_true")]
    pub memory_saver_enabled: bool,
    #[serde(default = "default_sleep_minutes")]
    pub tab_sleep_minutes: u32,
    // Per-Browser VPN, WireGuard & Encrypted DNS (DoH)
    #[serde(default = "default_off")]
    pub vpn_mode: String, // "off" | "proxy" | "wireguard"
    #[serde(default = "default_proxy_url")]
    pub vpn_proxy_url: String,
    #[serde(default)]
    pub active_wg_tunnel: Option<String>,
    #[serde(default = "default_doh")]
    pub doh_provider: String, // "off" | "cloudflare" | "quad9" | "google"
    // Agent Control & Antigravity Bridge (OFF by default for safety)
    pub agent_bridge_enabled: bool,
    pub agent_bridge_port: u16,
    pub agent_bridge_token: String,
    pub cdp_enabled: bool,
    pub cdp_port: u16,
}

fn default_openai_base_url() -> String {
    "https://api.openai.com/v1".to_string()
}

fn default_openai_model() -> String {
    "gpt-4o-mini".to_string()
}

fn default_openai_api_mode() -> String {
    "auto".to_string()
}

fn default_true() -> bool {
    true
}

fn default_sleep_minutes() -> u32 {
    3
}

fn default_off() -> String {
    "off".to_string()
}

fn default_proxy_url() -> String {
    "socks5://127.0.0.1:40000".to_string()
}

fn default_doh() -> String {
    "cloudflare".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        let download_dir = dirs::download_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Mash Brow")
            .to_string_lossy()
            .into_owned();

        Self {
            theme: "dark".to_string(),
            search_engine: "google".to_string(),
            homepage: "mash://newtab".to_string(),
            download_dir,
            max_http_segments: 8,
            intercept_downloads: true,
            adblock_enabled: true,
            adblock_whitelist: Vec::new(),
            ai_provider: "gemini".to_string(),
            gemini_api_key: String::new(),
            gemini_model: "gemini-2.5-flash".to_string(),
            openai_base_url: default_openai_base_url(),
            openai_api_key: String::new(),
            openai_model: default_openai_model(),
            openai_api_mode: default_openai_api_mode(),
            ollama_url: "http://127.0.0.1:11434".to_string(),
            ollama_model: "llama3.2".to_string(),
            cached_gemini_models: Vec::new(),
            cached_openai_models: Vec::new(),
            cached_ollama_models: Vec::new(),
            memory_saver_enabled: true,
            tab_sleep_minutes: 3,
            vpn_mode: "off".to_string(),
            vpn_proxy_url: default_proxy_url(),
            active_wg_tunnel: None,
            doh_provider: default_doh(),
            agent_bridge_enabled: false,
            agent_bridge_port: 17373,
            agent_bridge_token: Uuid::new_v4().to_string().replace('-', ""),
            cdp_enabled: false,
            cdp_port: 9222,
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("MashBrow");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn bridge_token_path() -> PathBuf {
    data_dir().join("bridge-token")
}

pub fn extensions_dir() -> PathBuf {
    let dir = data_dir().join("extensions");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn webview_profile_dir() -> PathBuf {
    let dir = data_dir().join("profile");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn load_settings() -> AppSettings {
    let path = settings_path();
    let mut settings: AppSettings = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    if settings.agent_bridge_token.trim().is_empty() {
        settings.agent_bridge_token = Uuid::new_v4().to_string().replace('-', "");
    }
    settings.max_http_segments = settings.max_http_segments.clamp(1, 16);
    let _ = fs::create_dir_all(&settings.download_dir);
    let _ = save_settings(&settings);
    settings
}

pub fn save_settings(settings: &AppSettings) -> Result<(), String> {
    let path = settings_path();
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    let _ = fs::write(bridge_token_path(), &settings.agent_bridge_token);
    let _ = fs::create_dir_all(&settings.download_dir);
    Ok(())
}
