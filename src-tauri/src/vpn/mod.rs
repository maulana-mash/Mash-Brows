use crate::settings::{data_dir, AppSettings};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireGuardProfile {
    pub name: String,
    pub path: String,
    pub endpoint: String,
    pub address: String,
    pub dns: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnStatus {
    pub mode: String, // "off" | "proxy" | "wireguard"
    pub doh_provider: String,
    pub proxy_url: String,
    pub active_wg_tunnel: Option<String>,
    pub wireguard_installed: bool,
    pub warp_cli_installed: bool,
    pub profiles: Vec<WireGuardProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicIpInfo {
    pub ip: String,
    pub country: String,
    pub city: String,
    pub isp: String,
    pub via_proxy: bool,
}

pub fn vpn_dir() -> PathBuf {
    let d = data_dir().join("vpn");
    let _ = fs::create_dir_all(&d);
    d
}

static WIREGUARD_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
static WARP_INSTALLED: OnceLock<bool> = OnceLock::new();

pub fn detect_wireguard_exe() -> Option<PathBuf> {
    WIREGUARD_PATH
        .get_or_init(|| {
            let candidates = [
                PathBuf::from(r"C:\Program Files\WireGuard\wireguard.exe"),
                PathBuf::from(r"C:\Program Files (x86)\WireGuard\wireguard.exe"),
            ];
            candidates.into_iter().find(|p| p.exists())
        })
        .clone()
}

pub fn detect_warp_cli() -> bool {
    *WARP_INSTALLED.get_or_init(|| {
        if Path::new(r"C:\Program Files\Cloudflare\Cloudflare WARP\warp-cli.exe").exists() {
            return true;
        }
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                if dir.join("warp-cli.exe").is_file() {
                    return true;
                }
            }
        }
        false
    })
}

pub fn list_wg_profiles() -> Vec<WireGuardProfile> {
    let dir = vpn_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("conf") {
            if let Ok(profile) = parse_wg_conf(&path) {
                out.push(profile);
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn import_wg_profile(src_path: &str) -> Result<WireGuardProfile, String> {
    let src = PathBuf::from(src_path.trim().trim_matches('"'));
    if !src.exists() || !src.is_file() {
        return Err(format!("File .conf tidak ditemukan: {}", src.display()));
    }
    let content = fs::read_to_string(&src).map_err(|e| format!("Gagal membaca file: {e}"))?;
    if !content.contains("[Interface]") || !content.contains("[Peer]") {
        return Err("File bukan konfigurasi WireGuard valid (harus berisi [Interface] dan [Peer]).".into());
    }
    let raw_stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("mashbrow-wg");
    // WireGuard Windows tunnel service names must be alphanumeric/hyphen/underscore, max 32 chars
    let safe_name: String = raw_stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(28)
        .collect();
    let dst = vpn_dir().join(format!("{safe_name}.conf"));
    fs::write(&dst, content).map_err(|e| format!("Gagal menyimpan profil: {e}"))?;
    parse_wg_conf(&dst)
}

pub fn remove_wg_profile(name: &str) -> Result<(), String> {
    let safe = sanitize_tunnel_name(name);
    let path = vpn_dir().join(format!("{safe}.conf"));
    if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Start a WireGuard tunnel via Windows WireGuard CLI (requests UAC elevation cleanly when needed).
#[cfg(windows)]
pub fn connect_wg_tunnel(name: &str) -> Result<String, String> {
    let wg = detect_wireguard_exe()
        .ok_or_else(|| "WireGuard belum terpasang di C:\\Program Files\\WireGuard\\wireguard.exe".to_string())?;
    let safe = sanitize_tunnel_name(name);
    let conf_path = vpn_dir().join(format!("{safe}.conf"));
    if !conf_path.exists() {
        return Err(format!("Profil WireGuard '{safe}' tidak ditemukan."));
    }

    // Request elevation cleanly via PowerShell Start-Process -Verb RunAs
    let ps_cmd = format!(
        "Start-Process -FilePath '{}' -ArgumentList '/installtunnelservice','{}' -Verb RunAs -Wait",
        wg.display(),
        conf_path.display()
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
        .status()
        .map_err(|e| format!("Gagal menjalankan WireGuard: {e}"))?;

    if status.success() {
        Ok(safe)
    } else {
        Err("Koneksi WireGuard dibatalkan atau membutuhkan izin Administrator (UAC).".into())
    }
}

#[cfg(not(windows))]
pub fn connect_wg_tunnel(_name: &str) -> Result<String, String> {
    Err("WireGuard tunnel service hanya didukung di Windows saat ini.".into())
}

#[cfg(windows)]
pub fn disconnect_wg_tunnel(name: &str) -> Result<(), String> {
    let wg = detect_wireguard_exe()
        .ok_or_else(|| "WireGuard tidak ditemukan.".to_string())?;
    let safe = sanitize_tunnel_name(name);
    let ps_cmd = format!(
        "Start-Process -FilePath '{}' -ArgumentList '/uninstalltunnelservice','{}' -Verb RunAs -Wait",
        wg.display(),
        safe
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
        .status()
        .map_err(|e| format!("Gagal memutus WireGuard: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("Pemutusan WireGuard dibatalkan atau gagal.".into())
    }
}

#[cfg(not(windows))]
pub fn disconnect_wg_tunnel(_name: &str) -> Result<(), String> {
    Ok(())
}

pub fn build_status(settings: &Arc<RwLock<AppSettings>>) -> VpnStatus {
    let s = settings.read().clone();
    VpnStatus {
        mode: s.vpn_mode,
        doh_provider: s.doh_provider,
        proxy_url: s.vpn_proxy_url,
        active_wg_tunnel: s.active_wg_tunnel,
        wireguard_installed: detect_wireguard_exe().is_some(),
        warp_cli_installed: detect_warp_cli(),
        profiles: list_wg_profiles(),
    }
}

/// Checks current public IP & geolocation (routes through Mash Brow's proxy if proxy mode is enabled).
pub async fn check_public_ip(settings: &Arc<RwLock<AppSettings>>) -> Result<PublicIpInfo, String> {
    let (mode, proxy_url) = {
        let s = settings.read();
        (s.vpn_mode.clone(), s.vpn_proxy_url.clone())
    };
    let mut builder = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10));
    let mut via_proxy = false;
    if mode == "proxy" && !proxy_url.trim().is_empty() {
        let proxy = reqwest::Proxy::all(proxy_url.trim())
            .map_err(|e| format!("Format proxy tidak valid ({proxy_url}): {e}"))?;
        builder = builder.proxy(proxy);
        via_proxy = true;
    }
    let client = builder.build().map_err(|e| e.to_string())?;
    let resp = client
        .get("https://ipwho.is/")
        .send()
        .await
        .map_err(|e| format!("Gagal mengecek IP publik: {e}"))?;
    let body: Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(PublicIpInfo {
        ip: body.get("ip").and_then(|v| v.as_str()).unwrap_or("-").to_string(),
        country: body.get("country").and_then(|v| v.as_str()).unwrap_or("-").to_string(),
        city: body.get("city").and_then(|v| v.as_str()).unwrap_or("-").to_string(),
        isp: body
            .pointer("/connection/isp")
            .and_then(|v| v.as_str())
            .unwrap_or("-")
            .to_string(),
        via_proxy,
    })
}

/// Builds Chromium/WebView2 CLI arguments shared across chrome + all child tab webviews.
pub fn build_browser_args(s: &AppSettings) -> Option<String> {
    let mut args: Vec<String> = Vec::new();

    if s.cdp_enabled {
        args.push(format!("--remote-debugging-port={}", s.cdp_port));
    }

    // Per-Browser SOCKS5/HTTP Proxy (works with Cloudflare WARP proxy, Tor, Clash, Sing-box, etc.)
    if s.vpn_mode == "proxy" && !s.vpn_proxy_url.trim().is_empty() {
        args.push(format!("--proxy-server={}", s.vpn_proxy_url.trim()));
        args.push("--proxy-bypass-list=localhost;127.0.0.1;tauri.localhost".to_string());
    }

    // Encrypted DNS-over-HTTPS (bypasses ISP DNS blocks natively)
    let doh_template = match s.doh_provider.as_str() {
        "cloudflare" => Some("https://cloudflare-dns.com/dns-query"),
        "quad9" => Some("https://dns.quad9.net/dns-query"),
        "google" => Some("https://dns.google/dns-query"),
        _ => None,
    };
    if let Some(tpl) = doh_template {
        args.push("--dns-over-https-mode=secure".to_string());
        args.push(format!("--dns-over-https-templates={tpl}"));
    }

    // Memory Saver Chromium flags
    if s.memory_saver_enabled {
        args.push("--disable-features=msSmartScreenProtection,msEdgeOnRamp,PreloadMediaEngagementData".to_string());
    }

    if args.is_empty() {
        None
    } else {
        Some(args.join(" "))
    }
}

fn parse_wg_conf(path: &Path) -> Result<WireGuardProfile, String> {
    let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("tunnel")
        .to_string();
    let mut endpoint = String::new();
    let mut address = String::new();
    let mut dns = String::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || !trimmed.contains('=') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            match key.as_str() {
                "endpoint" => endpoint = val,
                "address" => address = val,
                "dns" => dns = val,
                _ => {}
            }
        }
    }

    Ok(WireGuardProfile {
        name,
        path: path.to_string_lossy().into_owned(),
        endpoint: if endpoint.is_empty() { "-".into() } else { endpoint },
        address: if address.is_empty() { "-".into() } else { address },
        dns: if dns.is_empty() { "Auto".into() } else { dns },
    })
}

fn sanitize_tunnel_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(28)
        .collect()
}
