pub mod http_engine;
pub mod torrent_engine;

use crate::settings::AppSettings;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentView {
    pub id: usize,
    pub start: u64,
    pub current: u64,
    pub end: u64,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: String,
    pub kind: String, // "http" | "torrent"
    pub name: String,
    pub url: String,
    pub save_path: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub upload_speed_bps: u64,
    pub peers: u32,
    pub active_workers: u32,
    pub state: String, // "queued" | "downloading" | "paused" | "completed" | "error"
    pub error: Option<String>,
    pub segments: Vec<SegmentView>,
    pub created_at: u64,
    pub torrent_id: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsSnapshot {
    pub items: Vec<DownloadItem>,
    pub total_speed_bps: u64,
    pub active_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPromptView {
    pub prompt_id: String,
    pub kind: String, // "http" | "torrent"
    pub url: String,
    pub filename: String,
    pub total_bytes: u64,
    pub mime: String,
    pub save_dir: String,
    pub max_segments: u8,
    pub has_cookies: bool,
}

#[derive(Debug, Clone)]
pub struct PendingPrompt {
    pub view: DownloadPromptView,
    pub referer: Option<String>,
    pub cookie: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedMediaItem {
    pub url: String,
    pub filename: String,
    pub mime: String,
    pub size_bytes: u64,
    pub referer: Option<String>,
    pub kind: String, // "video" | "audio" | "torrent" | "document" | "file"
}

pub struct DownloadManager {
    pub http_tasks: Arc<RwLock<HashMap<String, Arc<http_engine::HttpDownloadTask>>>>,
    pub torrent: Arc<torrent_engine::TorrentEngine>,
    pub http_client: reqwest::Client,
    pending_prompts: RwLock<HashMap<String, PendingPrompt>>,
    detected_media: RwLock<HashMap<String, Vec<DetectedMediaItem>>>,
    settings: Arc<RwLock<AppSettings>>,
}

impl DownloadManager {
    pub fn new(settings: Arc<RwLock<AppSettings>>) -> Self {
        let http_client = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36 MashBrow/0.1")
            .pool_max_idle_per_host(16)
            .tcp_nodelay(true)
            .build()
            .expect("failed to build reqwest client");

        Self {
            http_tasks: Arc::new(RwLock::new(HashMap::new())),
            torrent: Arc::new(torrent_engine::TorrentEngine::new(settings.clone())),
            http_client,
            pending_prompts: RwLock::new(HashMap::new()),
            detected_media: RwLock::new(HashMap::new()),
            settings,
        }
    }

    /// Queue an IDM-style confirmation prompt (keeps sensitive cookies server-side in Rust).
    pub fn create_prompt(
        &self,
        url: String,
        filename_hint: Option<String>,
        total_bytes: u64,
        mime: Option<String>,
        referer: Option<String>,
        cookie: Option<String>,
    ) -> DownloadPromptView {
        let lower_url = url.to_ascii_lowercase();
        let mime_str = mime.unwrap_or_default();
        let lower_mime = mime_str.to_ascii_lowercase();

        let is_torrent = lower_url.starts_with("magnet:")
            || lower_url.ends_with(".torrent")
            || lower_url.contains(".torrent?")
            || lower_mime.contains("bittorrent");

        let filename = filename_hint
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                if lower_url.starts_with("magnet:") {
                    extract_magnet_dn(&url)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| guess_name_from_url(&url));

        let (save_dir, max_segments) = {
            let s = self.settings.read();
            (s.download_dir.clone(), s.max_http_segments.clamp(1, 16))
        };

        let prompt_id = format!(
            "prm-{}",
            uuid::Uuid::new_v4().to_string().split('-').next().unwrap_or("0")
        );
        let view = DownloadPromptView {
            prompt_id: prompt_id.clone(),
            kind: if is_torrent { "torrent".into() } else { "http".into() },
            url,
            filename,
            total_bytes,
            mime: mime_str,
            save_dir,
            max_segments,
            has_cookies: cookie.as_ref().map(|c| !c.is_empty()).unwrap_or(false),
        };

        self.pending_prompts.write().insert(
            prompt_id,
            PendingPrompt {
                view: view.clone(),
                referer,
                cookie,
            },
        );
        view
    }

    pub fn cancel_prompt(&self, prompt_id: &str) {
        self.pending_prompts.write().remove(prompt_id);
    }

    pub async fn confirm_prompt(
        self: &Arc<Self>,
        prompt_id: &str,
        filename: Option<String>,
        save_dir: Option<String>,
        max_segments: Option<u8>,
        app: Option<AppHandle>,
    ) -> Result<DownloadItem, String> {
        let pending = self
            .pending_prompts
            .write()
            .remove(prompt_id)
            .ok_or_else(|| "Dialog unduhan sudah kedaluwarsa atau dibatalkan.".to_string())?;

        let final_name = filename.filter(|s| !s.trim().is_empty()).or(Some(pending.view.filename));
        let dir = save_dir
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&pending.view.save_dir));
        let segs = max_segments
            .unwrap_or(pending.view.max_segments)
            .clamp(1, 16) as usize;

        self.add_download_with_opts(
            pending.view.url,
            final_name,
            Some(dir),
            Some(segs),
            pending.view.kind == "torrent",
            pending.referer,
            pending.cookie,
            app,
        )
        .await
    }

    pub fn record_detected_media(&self, tab_id: &str, item: DetectedMediaItem) -> usize {
        let mut map = self.detected_media.write();
        let list = map.entry(tab_id.to_string()).or_default();
        if !list.iter().any(|existing| existing.url == item.url) {
            if list.len() >= 25 {
                list.remove(0);
            }
            list.push(item);
        }
        list.len()
    }

    pub fn get_tab_media(&self, tab_id: &str) -> Vec<DetectedMediaItem> {
        self.detected_media
            .read()
            .get(tab_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn clear_tab_media(&self, tab_id: &str) {
        self.detected_media.write().remove(tab_id);
    }

    /// Start background ticker that pushes live download metrics to Chrome UI every 350ms.
    pub fn start_event_emitter(self: &Arc<Self>, app: AppHandle) {
        let mgr = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let mut last_had_active = false;
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                let snap = mgr.snapshot();
                let has_active = snap.active_count > 0;
                if has_active || last_had_active {
                    let _ = app.emit("downloads-updated", &snap);
                }
                last_had_active = has_active;
            }
        });
    }

    /// Smart entry point: routes magnet:? and .torrent URLs/paths to BitTorrent engine,
    /// and all HTTP/HTTPS URLs to our IDM-style Dynamic Multi-Segment HTTP engine.
    pub async fn add_download(
        self: &Arc<Self>,
        url_or_path: String,
        filename_hint: Option<String>,
        referer: Option<String>,
        cookie: Option<String>,
        app: Option<AppHandle>,
    ) -> Result<DownloadItem, String> {
        let lower = url_or_path.trim().to_ascii_lowercase();
        let is_torrent = lower.starts_with("magnet:")
            || lower.ends_with(".torrent")
            || lower.contains(".torrent?");
        self.add_download_with_opts(
            url_or_path,
            filename_hint,
            None,
            None,
            is_torrent,
            referer,
            cookie,
            app,
        )
        .await
    }

    pub async fn add_download_with_opts(
        self: &Arc<Self>,
        url_or_path: String,
        filename_hint: Option<String>,
        save_dir_override: Option<PathBuf>,
        max_segments_override: Option<usize>,
        force_torrent: bool,
        referer: Option<String>,
        cookie: Option<String>,
        app: Option<AppHandle>,
    ) -> Result<DownloadItem, String> {
        let trimmed = url_or_path.trim().to_string();
        if trimmed.is_empty() {
            return Err("URL atau path unduhan kosong".into());
        }

        let lower = trimmed.to_ascii_lowercase();
        let is_torrent = force_torrent
            || lower.starts_with("magnet:")
            || lower.ends_with(".torrent")
            || lower.contains(".torrent?");

        let item = if is_torrent {
            // If it's an HTTP(S) .torrent URL with session cookies/referer, fetch bytes via reqwest first
            // so Cloudflare/authenticated trackers work seamlessly before handing bytes to librqbit!
            if (lower.starts_with("http://") || lower.starts_with("https://"))
                && (cookie.is_some() || referer.is_some())
            {
                let mut req = self.http_client.get(&trimmed);
                if let Some(ref r) = referer {
                    req = req.header(reqwest::header::REFERER, r);
                }
                if let Some(ref c) = cookie {
                    req = req.header(reqwest::header::COOKIE, c);
                }
                let resp = req
                    .send()
                    .await
                    .map_err(|e| format!("Gagal mengunduh metadata .torrent: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("Server .torrent membalas HTTP {}", resp.status()));
                }
                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|e| format!("Gagal membaca isi .torrent: {e}"))?;
                self.torrent.add_bytes(bytes.to_vec(), trimmed).await?
            } else {
                self.torrent.add(&trimmed).await?
            }
        } else {
            let (default_dir, default_segs) = {
                let s = self.settings.read();
                (PathBuf::from(&s.download_dir), s.max_http_segments.clamp(1, 16) as usize)
            };
            let dir = save_dir_override.unwrap_or(default_dir);
            let max_segments = max_segments_override.unwrap_or(default_segs).clamp(1, 16);
            let task = http_engine::HttpDownloadTask::start(
                self.http_client.clone(),
                trimmed,
                dir,
                filename_hint,
                referer,
                cookie,
                max_segments,
            );
            let id = task.id.clone();
            let view = task.to_view();
            self.http_tasks.write().insert(id, task);
            view
        };

        if let Some(app_handle) = app {
            let _ = app_handle.emit("downloads-updated", self.snapshot());
        }
        Ok(item)
    }

    pub async fn pause(&self, id: &str, app: Option<AppHandle>) -> Result<(), String> {
        if let Some(task) = self.http_tasks.read().get(id).cloned() {
            task.pause();
        } else {
            self.torrent.pause(id).await?;
        }
        if let Some(app_handle) = app {
            let _ = app_handle.emit("downloads-updated", self.snapshot());
        }
        Ok(())
    }

    pub async fn resume(&self, id: &str, app: Option<AppHandle>) -> Result<(), String> {
        if let Some(task) = self.http_tasks.read().get(id).cloned() {
            let max_segments = self.settings.read().max_http_segments.clamp(1, 16) as usize;
            task.resume(self.http_client.clone(), max_segments);
        } else {
            self.torrent.resume(id).await?;
        }
        if let Some(app_handle) = app {
            let _ = app_handle.emit("downloads-updated", self.snapshot());
        }
        Ok(())
    }

    pub async fn remove(
        &self,
        id: &str,
        delete_files: bool,
        app: Option<AppHandle>,
    ) -> Result<(), String> {
        let removed_http = self.http_tasks.write().remove(id);
        if let Some(task) = removed_http {
            task.cancel(delete_files);
        } else {
            self.torrent.remove(id, delete_files).await?;
        }
        if let Some(app_handle) = app {
            let _ = app_handle.emit("downloads-updated", self.snapshot());
        }
        Ok(())
    }

    pub fn snapshot(&self) -> DownloadsSnapshot {
        let mut items: Vec<DownloadItem> = self
            .http_tasks
            .read()
            .values()
            .map(|t| t.to_view())
            .collect();

        items.extend(self.torrent.snapshot_items());
        items.sort_by(|a, b| b.created_at.cmp(&a.created_at));

        let total_speed_bps: u64 = items
            .iter()
            .filter(|i| i.state == "downloading")
            .map(|i| i.speed_bps)
            .sum();
        let active_count = items
            .iter()
            .filter(|i| i.state == "downloading" || i.state == "queued")
            .count();

        DownloadsSnapshot {
            items,
            total_speed_bps,
            active_count,
        }
    }
}

pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn extract_magnet_dn(magnet: &str) -> Option<String> {
    let parsed = url::Url::parse(magnet).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "dn" && !v.trim().is_empty() {
            return Some(format!("{}.torrent", v.trim()));
        }
    }
    Some("Magnet Torrent".into())
}

fn guess_name_from_url(raw: &str) -> String {
    url::Url::parse(raw)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut s| s.rfind(|seg| !seg.is_empty()))
                .map(|s| s.to_string())
        })
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "download.bin".into())
}
