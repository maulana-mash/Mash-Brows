use crate::settings::{data_dir, extensions_dir};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionInfo {
    pub id: String,
    pub webview_id: Option<String>,
    pub name: String,
    pub version: String,
    pub description: String,
    pub path: String,
    pub enabled: bool,
    pub popup_path: Option<String>,
    #[serde(default)]
    pub source_chrome_id: Option<String>,
    #[serde(default)]
    pub icon_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeProfileSummary {
    pub profile_dir: String,
    pub display_name: String,
    pub extension_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeImportReport {
    pub profile_dir: String,
    pub imported: Vec<ExtensionInfo>,
    pub skipped: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestJson {
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    default_locale: Option<String>,
    icons: Option<serde_json::Value>,
    action: Option<ManifestAction>,
    browser_action: Option<ManifestAction>,
}

#[derive(Debug, Deserialize)]
struct ManifestAction {
    default_popup: Option<String>,
    default_icon: Option<serde_json::Value>,
}

pub struct ExtensionManager {
    extensions: RwLock<Vec<ExtensionInfo>>,
}

impl ExtensionManager {
    pub fn new() -> Self {
        let mgr = Self {
            extensions: RwLock::new(Vec::new()),
        };
        mgr.rescan_disk();
        mgr
    }

    fn registry_path() -> PathBuf {
        data_dir().join("extensions-registry.json")
    }

    pub fn list(&self) -> Vec<ExtensionInfo> {
        self.extensions.read().clone()
    }

    pub fn rescan_disk(&self) {
        let mut loaded: Vec<ExtensionInfo> = fs::read_to_string(Self::registry_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        // Keep only extensions whose folder still contains manifest.json and refresh i18n metadata
        loaded.retain(|ext| Path::new(&ext.path).join("manifest.json").exists());
        for ext in &mut loaded {
            if ext.name.starts_with("__MSG_")
                || ext.name == ext.id
                || ext.description.starts_with("__MSG_")
                || ext.icon_data_url.is_none()
            {
                if let Ok(fresh) = parse_extension_dir(Path::new(&ext.path), ext.source_chrome_id.clone()) {
                    ext.name = fresh.name;
                    ext.version = fresh.version;
                    ext.description = fresh.description;
                    ext.popup_path = fresh.popup_path;
                    ext.icon_data_url = fresh.icon_data_url;
                }
            }
        }

        // Also auto-register any unpacked folders already sitting in extensions_dir()
        if let Ok(entries) = fs::read_dir(extensions_dir()) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() && p.join("manifest.json").exists() {
                    let path_str = p.to_string_lossy().into_owned();
                    if !loaded.iter().any(|e| e.path.eq_ignore_ascii_case(&path_str)) {
                        let chrome_id = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .and_then(|s| s.strip_prefix("chrome-"))
                            .map(|s| s.to_string());
                        if let Ok(info) = parse_extension_dir(&p, chrome_id) {
                            loaded.push(info);
                        }
                    }
                }
            }
        }

        *self.extensions.write() = loaded;
        self.save_registry();
    }

    fn save_registry(&self) {
        let list = self.extensions.read().clone();
        if let Ok(json) = serde_json::to_string_pretty(&list) {
            let _ = fs::write(Self::registry_path(), json);
        }
    }

    /// Install either an unpacked folder (containing manifest.json) OR a `.crx` / `.zip` file.
    pub fn install_from_path(&self, raw_path: &str) -> Result<ExtensionInfo, String> {
        let src = PathBuf::from(raw_path.trim().trim_matches('"'));
        if !src.exists() {
            return Err(format!("Path tidak ditemukan: {}", src.display()));
        }

        let target_dir = if src.is_dir() {
            if !src.join("manifest.json").exists() {
                return Err("Folder tidak memiliki manifest.json (bukan ekstensi Chrome valid)".into());
            }
            // Copy unpacked folder into managed extensions directory so it persists cleanly
            let folder_id = format!(
                "ext-{}",
                uuid::Uuid::new_v4().to_string().split('-').next().unwrap_or("0")
            );
            let dst = extensions_dir().join(&folder_id);
            copy_dir_recursive(&src, &dst).map_err(|e| format!("Gagal menyalin folder: {e}"))?;
            dst
        } else {
            // Treat as .crx or .zip archive
            let bytes = fs::read(&src).map_err(|e| format!("Gagal membaca file: {e}"))?;
            let zip_slice = strip_crx_header(&bytes)?;
            let folder_id = format!(
                "ext-{}",
                uuid::Uuid::new_v4().to_string().split('-').next().unwrap_or("0")
            );
            let dst = extensions_dir().join(&folder_id);
            extract_zip_bytes(zip_slice, &dst)?;
            if !dst.join("manifest.json").exists() {
                let _ = fs::remove_dir_all(&dst);
                return Err("Arsip .crx/.zip tidak berisi manifest.json di root".into());
            }
            dst
        };

        let info = parse_extension_dir(&target_dir, None)?;
        {
            let mut list = self.extensions.write();
            list.retain(|e| e.path != info.path);
            list.push(info.clone());
        }
        self.save_registry();
        Ok(info)
    }

    /// Import all installed extensions from a local Google Chrome profile (e.g. "Profile 10").
    pub fn import_chrome_profile(&self, profile_dir: &str) -> Result<ChromeImportReport, String> {
        let user_data = chrome_user_data_dir()
            .ok_or_else(|| "Folder User Data Google Chrome tidak ditemukan".to_string())?;
        let ext_root = user_data.join(profile_dir.trim()).join("Extensions");
        if !ext_root.is_dir() {
            return Err(format!(
                "Folder ekstensi Chrome tidak ditemukan: {}",
                ext_root.display()
            ));
        }

        let mut imported = Vec::new();
        let mut skipped = Vec::new();
        let mut errors = Vec::new();

        let entries = fs::read_dir(&ext_root)
            .map_err(|e| format!("Gagal membaca folder ekstensi Chrome: {e}"))?;

        for entry in entries.flatten() {
            let ext_id_dir = entry.path();
            if !ext_id_dir.is_dir() {
                continue;
            }
            let chrome_id = entry.file_name().to_string_lossy().into_owned();
            if chrome_id.eq_ignore_ascii_case("Temp") || chrome_id.starts_with('.') {
                continue;
            }

            // Pick the latest version subfolder containing manifest.json
            let mut versions: Vec<PathBuf> = fs::read_dir(&ext_id_dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .map(|v| v.path())
                .filter(|p| p.is_dir() && p.join("manifest.json").exists())
                .collect();
            versions.sort();
            let Some(latest_ver_dir) = versions.pop() else {
                skipped.push(chrome_id);
                continue;
            };

            let dst = extensions_dir().join(format!("chrome-{chrome_id}"));
            if dst.exists() {
                let _ = fs::remove_dir_all(&dst);
            }
            if let Err(e) = copy_dir_recursive(&latest_ver_dir, &dst) {
                errors.push(format!("{chrome_id}: gagal salin ({e})"));
                continue;
            }

            match parse_extension_dir(&dst, Some(chrome_id.clone())) {
                Ok(info) => {
                    {
                        let mut list = self.extensions.write();
                        list.retain(|e| {
                            e.id != info.id
                                && e.source_chrome_id.as_deref() != Some(chrome_id.as_str())
                        });
                        list.push(info.clone());
                    }
                    imported.push(info);
                }
                Err(e) => {
                    let _ = fs::remove_dir_all(&dst);
                    errors.push(format!("{chrome_id}: {e}"));
                }
            }
        }

        self.save_registry();
        Ok(ChromeImportReport {
            profile_dir: profile_dir.to_string(),
            imported,
            skipped,
            errors,
        })
    }

    pub fn set_webview_id(&self, id: &str, webview_id: String) {
        let mut list = self.extensions.write();
        if let Some(ext) = list.iter_mut().find(|e| e.id == id) {
            ext.webview_id = Some(webview_id);
        }
        drop(list);
        self.save_registry();
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<ExtensionInfo, String> {
        let mut list = self.extensions.write();
        let ext = list
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| "Ekstensi tidak ditemukan".to_string())?;
        ext.enabled = enabled;
        let cloned = ext.clone();
        drop(list);
        self.save_registry();
        Ok(cloned)
    }

    pub fn remove(&self, id: &str) -> Result<Option<String>, String> {
        let mut list = self.extensions.write();
        let idx = list
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| "Ekstensi tidak ditemukan".to_string())?;
        let removed = list.remove(idx);
        drop(list);
        self.save_registry();

        // Only delete folder if inside our managed extensions directory
        let ext_path = PathBuf::from(&removed.path);
        if ext_path.starts_with(extensions_dir()) {
            let _ = fs::remove_dir_all(&ext_path);
        }
        Ok(removed.webview_id)
    }
}

/// Strips CRX2 or CRX3 binary header to expose the raw ZIP payload.
/// Also accepts raw `.zip` bytes starting with `PK\x03\x04`.
pub fn strip_crx_header(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.len() < 12 {
        return Err("File terlalu kecil untuk .crx atau .zip".into());
    }
    // Raw ZIP
    if &bytes[0..4] == b"PK\x03\x04" {
        return Ok(bytes);
    }
    // Chrome CRX magic "Cr24"
    if &bytes[0..4] == b"Cr24" {
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        match version {
            2 => {
                if bytes.len() < 16 {
                    return Err("Header CRX2 rusak".into());
                }
                let pubkey_len =
                    u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
                let sig_len =
                    u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
                let offset = 16usize
                    .checked_add(pubkey_len)
                    .and_then(|v| v.checked_add(sig_len))
                    .ok_or("Header CRX2 overflow")?;
                if offset >= bytes.len() {
                    return Err("Offset ZIP CRX2 melebihi ukuran file".into());
                }
                return Ok(&bytes[offset..]);
            }
            3 => {
                let header_size =
                    u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
                let offset = 12usize
                    .checked_add(header_size)
                    .ok_or("Header CRX3 overflow")?;
                if offset >= bytes.len() {
                    return Err("Offset ZIP CRX3 melebihi ukuran file".into());
                }
                return Ok(&bytes[offset..]);
            }
            v => return Err(format!("Versi CRX tidak didukung: {v}")),
        }
    }
    // Fallback: search for PK\x03\x04 signature in first 64 KB
    if let Some(pos) = bytes
        .windows(4)
        .take(65536)
        .position(|w| w == b"PK\x03\x04")
    {
        return Ok(&bytes[pos..]);
    }
    Err("Format file bukan .crx atau .zip yang valid".into())
}

fn extract_zip_bytes(zip_bytes: &[u8], dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let reader = Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("Gagal buka ZIP: {e}"))?;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = file.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = dst.join(rel);
        if file.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out_file = fs::File::create(&out_path).map_err(|e| e.to_string())?;
            let mut buf = Vec::new();
            file.read_to_end(&mut buf).map_err(|e| e.to_string())?;
            std::io::Write::write_all(&mut out_file, &buf).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn chrome_user_data_dir() -> Option<PathBuf> {
    let base = dirs::data_local_dir()?;
    let dir = base.join("Google").join("Chrome").join("User Data");
    dir.is_dir().then_some(dir)
}

/// Discover local Google Chrome profiles that contain installed extensions.
pub fn list_chrome_profiles() -> Vec<ChromeProfileSummary> {
    let Some(user_data) = chrome_user_data_dir() else {
        return Vec::new();
    };

    // Read friendly display names from Chrome's `Local State` JSON if available
    let mut friendly_names = std::collections::HashMap::<String, String>::new();
    if let Ok(raw) = fs::read_to_string(user_data.join("Local State")) {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(cache) = json
                .get("profile")
                .and_then(|p| p.get("info_cache"))
                .and_then(|c| c.as_object())
            {
                for (dir_name, meta) in cache {
                    if let Some(name) = meta.get("name").and_then(|v| v.as_str()) {
                        if !name.trim().is_empty() {
                            friendly_names.insert(dir_name.clone(), name.trim().to_string());
                        }
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(&user_data) else {
        return out;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        if dir_name != "Default" && !dir_name.starts_with("Profile ") {
            continue;
        }
        let ext_dir = p.join("Extensions");
        if !ext_dir.is_dir() {
            continue;
        }
        let count = fs::read_dir(&ext_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                e.path().is_dir() && !n.eq_ignore_ascii_case("Temp") && !n.starts_with('.')
            })
            .count();
        if count == 0 {
            continue;
        }
        let display_name = friendly_names
            .get(&dir_name)
            .cloned()
            .unwrap_or_else(|| dir_name.clone());
        out.push(ChromeProfileSummary {
            profile_dir: dir_name,
            display_name,
            extension_count: count,
        });
    }

    out.sort_by(|a, b| {
        let key = |s: &str| -> (u8, u32, String) {
            if s == "Default" {
                (0, 0, s.to_string())
            } else if let Some(num) = s.strip_prefix("Profile ").and_then(|n| n.parse::<u32>().ok()) {
                (1, num, s.to_string())
            } else {
                (2, 0, s.to_string())
            }
        };
        key(&a.profile_dir).cmp(&key(&b.profile_dir))
    });
    out
}

fn resolve_chrome_i18n(dir: &Path, raw: &str, default_locale: Option<&str>) -> String {
    let trimmed = raw.trim();
    if !trimmed.starts_with("__MSG_") || !trimmed.ends_with("__") {
        return trimmed.to_string();
    }
    let key = &trimmed[6..trimmed.len() - 2];
    if key.is_empty() {
        return trimmed.to_string();
    }

    let locales_dir = dir.join("_locales");
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(loc) = default_locale {
        candidates.push(locales_dir.join(loc).join("messages.json"));
    }
    for fallback in ["en", "en_US", "en_GB", "id"] {
        candidates.push(locales_dir.join(fallback).join("messages.json"));
    }
    if let Ok(entries) = fs::read_dir(&locales_dir) {
        for entry in entries.flatten() {
            let p = entry.path().join("messages.json");
            if p.is_file() && !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }

    for path in candidates {
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let clean = content.trim_start_matches('\u{feff}');
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(clean)
        else {
            continue;
        };
        if let Some((_, val)) = map.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            if let Some(msg) = val.get("message").and_then(|m| m.as_str()) {
                let msg = msg.trim();
                if !msg.is_empty() {
                    return msg.to_string();
                }
            }
        }
    }
    trimmed.to_string()
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn pick_icon_rel_path(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        return Some(s.to_string());
    }
    if let Some(map) = val.as_object() {
        for key in ["48", "64", "128", "32", "24", "16"] {
            if let Some(s) = map.get(key).and_then(|v| v.as_str()) {
                return Some(s.to_string());
            }
        }
        if let Some((_, first)) = map.iter().next() {
            if let Some(s) = first.as_str() {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn extract_extension_icon_data_url(dir: &Path, manifest: &ManifestJson) -> Option<String> {
    let rel = manifest
        .icons
        .as_ref()
        .and_then(pick_icon_rel_path)
        .or_else(|| {
            manifest
                .action
                .as_ref()
                .and_then(|a| a.default_icon.as_ref())
                .and_then(pick_icon_rel_path)
        })
        .or_else(|| {
            manifest
                .browser_action
                .as_ref()
                .and_then(|a| a.default_icon.as_ref())
                .and_then(pick_icon_rel_path)
        })?;

    let icon_path = dir.join(rel.trim_start_matches('/'));
    let bytes = fs::read(&icon_path).ok()?;
    if bytes.is_empty() || bytes.len() > 256 * 1024 {
        return None;
    }
    let ext = icon_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        _ => "image/png",
    };
    Some(format!("data:{mime};base64,{}", encode_base64(&bytes)))
}

fn parse_extension_dir(dir: &Path, source_chrome_id: Option<String>) -> Result<ExtensionInfo, String> {
    let manifest_raw = fs::read_to_string(dir.join("manifest.json"))
        .map_err(|e| format!("Gagal baca manifest.json: {e}"))?;
    let clean = manifest_raw.trim_start_matches('\u{feff}');
    let manifest: ManifestJson =
        serde_json::from_str(clean).map_err(|e| format!("manifest.json invalid: {e}"))?;

    let id = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("extension")
        .to_string();

    let default_locale = manifest.default_locale.as_deref();
    let name = manifest
        .name
        .as_deref()
        .map(|s| resolve_chrome_i18n(dir, s, default_locale))
        .filter(|s| !s.is_empty() && !s.starts_with("__MSG_"))
        .unwrap_or_else(|| id.clone());
    let version = manifest.version.clone().unwrap_or_else(|| "1.0".to_string());
    let description = manifest
        .description
        .as_deref()
        .map(|s| resolve_chrome_i18n(dir, s, default_locale))
        .filter(|s| !s.is_empty() && !s.starts_with("__MSG_"))
        .unwrap_or_else(|| "Chrome / Edge Extension".to_string());
    let icon_data_url = extract_extension_icon_data_url(dir, &manifest);
    let popup_path = manifest
        .action
        .and_then(|a| a.default_popup)
        .or_else(|| manifest.browser_action.and_then(|a| a.default_popup));

    Ok(ExtensionInfo {
        id,
        webview_id: None,
        name,
        version,
        description,
        path: dir.to_string_lossy().into_owned(),
        enabled: true,
        popup_path,
        source_chrome_id,
        icon_data_url,
    })
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else {
            fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_crx3_header_correctly() {
        let mut fake_crx = Vec::new();
        fake_crx.extend_from_slice(b"Cr24");
        fake_crx.extend_from_slice(&3u32.to_le_bytes());
        fake_crx.extend_from_slice(&4u32.to_le_bytes()); // 4-byte header
        fake_crx.extend_from_slice(b"ABCD");
        fake_crx.extend_from_slice(b"PK\x03\x04payload");
        let zip = strip_crx_header(&fake_crx).unwrap();
        assert_eq!(zip, b"PK\x03\x04payload");
    }
}
