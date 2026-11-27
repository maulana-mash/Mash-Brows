use super::{now_unix_ms, DownloadItem};
use crate::settings::AppSettings;
use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, Session};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::OnceCell;

pub struct TorrentEngine {
    session: OnceCell<Arc<Session>>,
    settings: Arc<RwLock<AppSettings>>,
    created_timestamps: RwLock<HashMap<usize, u64>>,
    source_urls: RwLock<HashMap<usize, String>>,
}

impl TorrentEngine {
    pub fn new(settings: Arc<RwLock<AppSettings>>) -> Self {
        Self {
            session: OnceCell::new(),
            settings,
            created_timestamps: RwLock::new(HashMap::new()),
            source_urls: RwLock::new(HashMap::new()),
        }
    }

    async fn get_or_init_session(&self) -> Result<Arc<Session>, String> {
        let dir = PathBuf::from(self.settings.read().download_dir.clone());
        let _ = std::fs::create_dir_all(&dir);
        self.session
            .get_or_try_init(|| async move {
                Session::new(dir)
                    .await
                    .map_err(|e| format!("Gagal inisialisasi BitTorrent engine: {e:#}"))
            })
            .await
            .cloned()
    }

    pub async fn add(&self, magnet_or_path: &str) -> Result<DownloadItem, String> {
        let session = self.get_or_init_session().await?;
        let trimmed = magnet_or_path.trim().trim_matches('"');

        let add_torrent = if trimmed.starts_with("magnet:")
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
        {
            AddTorrent::from_url(trimmed)
        } else if Path::new(trimmed).exists() {
            AddTorrent::from_local_filename(trimmed)
                .map_err(|e| format!("Gagal membaca file .torrent: {e:#}"))?
        } else {
            return Err("Masukkan magnet:? link, URL .torrent, atau path file .torrent yang valid".into());
        };

        let opts = AddTorrentOptions {
            overwrite: true,
            ..Default::default()
        };

        let resp = session
            .add_torrent(add_torrent, Some(opts))
            .await
            .map_err(|e| format!("Gagal menambahkan torrent: {e:#}"))?;

        let Some(handle) = resp.into_handle() else {
            return Err("Torrent tidak menghasilkan handle aktif".into());
        };

        let tid = handle.id();
        let ts = now_unix_ms();
        self.created_timestamps.write().insert(tid, ts);
        self.source_urls.write().insert(tid, trimmed.to_string());

        Ok(self.handle_to_item(tid, &handle))
    }

    /// Add a torrent directly from downloaded `.torrent` bytes (e.g. fetched with WebView2 cookies).
    pub async fn add_bytes(&self, bytes: Vec<u8>, source_url: String) -> Result<DownloadItem, String> {
        let session = self.get_or_init_session().await?;
        let opts = AddTorrentOptions {
            overwrite: true,
            ..Default::default()
        };
        let resp = session
            .add_torrent(AddTorrent::from_bytes(bytes), Some(opts))
            .await
            .map_err(|e| format!("File .torrent tidak valid atau gagal dimuat: {e:#}"))?;

        let Some(handle) = resp.into_handle() else {
            return Err("Torrent tidak menghasilkan handle aktif".into());
        };

        let tid = handle.id();
        self.created_timestamps.write().insert(tid, now_unix_ms());
        self.source_urls.write().insert(tid, source_url);
        Ok(self.handle_to_item(tid, &handle))
    }

    pub async fn pause(&self, download_id: &str) -> Result<(), String> {
        let tid = parse_tid(download_id)?;
        let Some(session) = self.session.get() else {
            return Err("Engine BitTorrent belum aktif".into());
        };
        let handle = session
            .get(TorrentIdOrHash::Id(tid))
            .ok_or("Torrent tidak ditemukan")?;
        session
            .pause(&handle)
            .await
            .map_err(|e| format!("Gagal pause torrent: {e:#}"))
    }

    pub async fn resume(&self, download_id: &str) -> Result<(), String> {
        let tid = parse_tid(download_id)?;
        let Some(session) = self.session.get() else {
            return Err("Engine BitTorrent belum aktif".into());
        };
        let handle = session
            .get(TorrentIdOrHash::Id(tid))
            .ok_or("Torrent tidak ditemukan")?;
        session
            .unpause(&handle)
            .await
            .map_err(|e| format!("Gagal resume torrent: {e:#}"))
    }

    pub async fn remove(&self, download_id: &str, delete_files: bool) -> Result<(), String> {
        let tid = parse_tid(download_id)?;
        let Some(session) = self.session.get() else {
            return Ok(());
        };
        session
            .delete(TorrentIdOrHash::Id(tid), delete_files)
            .await
            .map_err(|e| format!("Gagal menghapus torrent: {e:#}"))?;
        self.created_timestamps.write().remove(&tid);
        self.source_urls.write().remove(&tid);
        Ok(())
    }

    pub fn snapshot_items(&self) -> Vec<DownloadItem> {
        let Some(session) = self.session.get() else {
            return Vec::new();
        };
        session.with_torrents(|torrents| {
            torrents
                .map(|(tid, handle)| self.handle_to_item(tid, handle))
                .collect()
        })
    }

    fn handle_to_item(
        &self,
        tid: usize,
        handle: &Arc<librqbit::ManagedTorrent>,
    ) -> DownloadItem {
        let stats = handle.stats();
        let name = handle
            .name()
            .unwrap_or_else(|| format!("Torrent #{tid} ({})", handle.shared().info_hash.as_string()));
        let save_path = self.settings.read().download_dir.clone();

        let (speed_bps, upload_speed_bps, peers) = match &stats.live {
            Some(live) => (
                live.download_speed.as_bytes(),
                live.upload_speed.as_bytes(),
                live.snapshot.peer_stats.live as u32,
            ),
            None => (0, 0, 0),
        };

        let state = if stats.finished {
            "completed".to_string()
        } else {
            match stats.state.to_string().as_str() {
                "paused" => "paused".to_string(),
                "live" => "downloading".to_string(),
                "error" => "error".to_string(),
                _ => "queued".to_string(),
            }
        };

        let created_at = *self
            .created_timestamps
            .read()
            .get(&tid)
            .unwrap_or(&0);
        let url = self
            .source_urls
            .read()
            .get(&tid)
            .cloned()
            .unwrap_or_else(|| format!("magnet:?xt=urn:btih:{}", handle.shared().info_hash.as_string()));

        DownloadItem {
            id: format!("torrent-{tid}"),
            kind: "torrent".to_string(),
            name,
            url,
            save_path,
            total_bytes: stats.total_bytes,
            downloaded_bytes: stats.progress_bytes,
            speed_bps,
            upload_speed_bps,
            peers,
            active_workers: peers,
            state,
            error: stats.error,
            segments: Vec::new(),
            created_at,
            torrent_id: Some(tid),
        }
    }
}

fn parse_tid(id: &str) -> Result<usize, String> {
    id.strip_prefix("torrent-")
        .unwrap_or(id)
        .parse::<usize>()
        .map_err(|_| format!("ID torrent tidak valid: {id}"))
}
