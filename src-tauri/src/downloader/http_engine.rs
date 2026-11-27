use super::{now_unix_ms, DownloadItem, SegmentView};
use parking_lot::{Mutex, RwLock};
use reqwest::header::{ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, COOKIE, RANGE, REFERER};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use url::Url;
use uuid::Uuid;

/// Minimum remaining bytes required before an idle sibling worker steals half of a slow segment.
const MIN_STEAL_BYTES: u64 = 512 * 1024;
/// Minimum file size to enable multi-segment acceleration.
const MIN_MULTI_SEGMENT_SIZE: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
struct Segment {
    id: usize,
    start: u64,
    current: u64,
    end: u64, // exclusive
    done: bool,
    assigned: bool,
}

struct TaskMeta {
    name: String,
    final_path: PathBuf,
    part_path: PathBuf,
    total_bytes: u64,
    supports_ranges: bool,
    state: String,
    error: Option<String>,
    referer: Option<String>,
    cookie: Option<String>,
}

pub struct HttpDownloadTask {
    pub id: String,
    pub url: String,
    created_at: u64,
    meta: RwLock<TaskMeta>,
    segments: Mutex<Vec<Segment>>,
    downloaded_bytes: AtomicU64,
    speed_bps: AtomicU64,
    active_workers: AtomicU32,
    cancel_token: Mutex<CancellationToken>,
}

impl HttpDownloadTask {
    pub fn start(
        client: reqwest::Client,
        url: String,
        download_dir: PathBuf,
        filename_hint: Option<String>,
        referer: Option<String>,
        cookie: Option<String>,
        max_segments: usize,
    ) -> Arc<Self> {
        let id = format!("http-{}", Uuid::new_v4().to_string().split('-').next().unwrap_or("0"));
        let guessed_name = filename_hint
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| filename_from_url(&url));
        let sanitized = sanitize_filename(&guessed_name);
        let _ = fs::create_dir_all(&download_dir);
        let final_path = unique_path(&download_dir, &sanitized);
        let part_path = PathBuf::from(format!("{}.mbpart", final_path.display()));

        let task = Arc::new(Self {
            id,
            url,
            created_at: now_unix_ms(),
            meta: RwLock::new(TaskMeta {
                name: final_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or(sanitized),
                final_path,
                part_path,
                total_bytes: 0,
                supports_ranges: false,
                state: "queued".to_string(),
                error: None,
                referer,
                cookie,
            }),
            segments: Mutex::new(Vec::new()),
            downloaded_bytes: AtomicU64::new(0),
            speed_bps: AtomicU64::new(0),
            active_workers: AtomicU32::new(0),
            cancel_token: Mutex::new(CancellationToken::new()),
        });

        let task_clone = Arc::clone(&task);
        tauri::async_runtime::spawn(async move {
            task_clone.run_initial(client, max_segments).await;
        });

        task
    }

    pub fn pause(&self) {
        self.cancel_token.lock().cancel();
        let mut meta = self.meta.write();
        if meta.state == "downloading" || meta.state == "queued" {
            meta.state = "paused".to_string();
        }
        self.speed_bps.store(0, Ordering::Relaxed);
    }

    pub fn cancel(&self, delete_files: bool) {
        self.cancel_token.lock().cancel();
        self.speed_bps.store(0, Ordering::Relaxed);
        let meta = self.meta.read();
        if delete_files {
            let _ = fs::remove_file(&meta.part_path);
            let _ = fs::remove_file(&meta.final_path);
        }
    }

    pub fn resume(self: &Arc<Self>, client: reqwest::Client, max_segments: usize) {
        let should_start = {
            let mut meta = self.meta.write();
            if meta.state == "paused" || meta.state == "error" {
                meta.state = "downloading".to_string();
                meta.error = None;
                true
            } else {
                false
            }
        };
        if !should_start {
            return;
        }
        // Reset cancellation token and release assignment flags for unfinished segments
        *self.cancel_token.lock() = CancellationToken::new();
        {
            let mut segs = self.segments.lock();
            for s in segs.iter_mut() {
                if !s.done {
                    s.assigned = false;
                }
            }
        }
        let task_clone = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let (total, supports_ranges) = {
                let m = task_clone.meta.read();
                (m.total_bytes, m.supports_ranges)
            };
            if total == 0 || !supports_ranges {
                task_clone.run_initial(client, max_segments).await;
            } else {
                task_clone.run_segmented(client, max_segments).await;
            }
        });
    }

    pub fn to_view(&self) -> DownloadItem {
        let meta = self.meta.read();
        let segs: Vec<SegmentView> = self
            .segments
            .lock()
            .iter()
            .map(|s| SegmentView {
                id: s.id,
                start: s.start,
                current: s.current,
                end: s.end,
                done: s.done,
            })
            .collect();

        DownloadItem {
            id: self.id.clone(),
            kind: "http".to_string(),
            name: meta.name.clone(),
            url: self.url.clone(),
            save_path: meta.final_path.to_string_lossy().into_owned(),
            total_bytes: meta.total_bytes,
            downloaded_bytes: self.downloaded_bytes.load(Ordering::Relaxed),
            speed_bps: self.speed_bps.load(Ordering::Relaxed),
            upload_speed_bps: 0,
            peers: 0,
            active_workers: self.active_workers.load(Ordering::Relaxed),
            state: meta.state.clone(),
            error: meta.error.clone(),
            segments: segs,
            created_at: self.created_at,
            torrent_id: None,
        }
    }

    async fn run_initial(self: Arc<Self>, client: reqwest::Client, max_segments: usize) {
        let token = self.cancel_token.lock().clone();
        self.meta.write().state = "downloading".to_string();

        // 1. Probe file metadata using Range: bytes=0-0 (more compatible than HEAD across CDNs)
        let (referer, cookie) = {
            let m = self.meta.read();
            (m.referer.clone(), m.cookie.clone())
        };

        let mut probe_req = client.get(&self.url).header(RANGE, "bytes=0-0");
        if let Some(ref r) = referer {
            probe_req = probe_req.header(REFERER, r);
        }
        if let Some(ref c) = cookie {
            probe_req = probe_req.header(COOKIE, c);
        }

        let probe_res = tokio::select! {
            _ = token.cancelled() => return,
            r = probe_req.send() => r,
        };

        let resp = match probe_res {
            Ok(r) if r.status().is_success() || r.status().as_u16() == 206 => r,
            Ok(r) => {
                let mut m = self.meta.write();
                m.state = "error".to_string();
                m.error = Some(format!("HTTP {}", r.status()));
                return;
            }
            Err(e) => {
                let mut m = self.meta.write();
                m.state = "error".to_string();
                m.error = Some(format!("Koneksi gagal: {e}"));
                return;
            }
        };

        // Refine filename from Content-Disposition if server supplied one
        if let Some(cd) = resp.headers().get(CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()) {
            if let Some(fname) = parse_content_disposition(cd) {
                let sanitized = sanitize_filename(&fname);
                let mut m = self.meta.write();
                if let Some(parent) = m.final_path.parent().map(|p| p.to_path_buf()) {
                    let next_final = unique_path(&parent, &sanitized);
                    m.part_path = PathBuf::from(format!("{}.mbpart", next_final.display()));
                    m.name = next_final
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or(sanitized);
                    m.final_path = next_final;
                }
            }
        }

        let is_partial = resp.status().as_u16() == 206;
        let accept_ranges = resp
            .headers()
            .get(ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.to_ascii_lowercase().contains("bytes"))
            .unwrap_or(false);

        let total_bytes = if is_partial {
            resp.headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_total)
                .unwrap_or(0)
        } else {
            resp.headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
        };

        let supports_ranges = (is_partial || accept_ranges) && total_bytes >= MIN_MULTI_SEGMENT_SIZE && max_segments > 1;

        {
            let mut m = self.meta.write();
            m.total_bytes = total_bytes;
            m.supports_ranges = supports_ranges;
        }

        if supports_ranges {
            drop(resp); // Close 1-byte probe response
            self.init_segments(total_bytes, max_segments);
            self.run_segmented(client, max_segments).await;
        } else if !is_partial {
            // Server already started streaming full 200 OK body — reuse it directly!
            self.run_single_stream(resp, token).await;
        } else {
            drop(resp);
            self.run_single_fresh(client, token).await;
        }
    }

    fn init_segments(&self, total_bytes: u64, max_segments: usize) {
        let count = max_segments.clamp(1, 16);
        let chunk = total_bytes / count as u64;
        let mut segs = Vec::with_capacity(count);
        for i in 0..count {
            let start = i as u64 * chunk;
            let end = if i == count - 1 {
                total_bytes
            } else {
                (i as u64 + 1) * chunk
            };
            segs.push(Segment {
                id: i,
                start,
                current: start,
                end,
                done: false,
                assigned: false,
            });
        }
        *self.segments.lock() = segs;
        self.downloaded_bytes.store(0, Ordering::Relaxed);
    }

    /// IDM-style Dynamic Multi-Segment Download with real-time Work Stealing.
    async fn run_segmented(self: Arc<Self>, client: reqwest::Client, max_segments: usize) {
        let token = self.cancel_token.lock().clone();
        let (part_path, final_path, total_bytes, referer, cookie) = {
            let m = self.meta.read();
            (
                m.part_path.clone(),
                m.final_path.clone(),
                m.total_bytes,
                m.referer.clone(),
                m.cookie.clone(),
            )
        };

        let file = match OpenOptions::new()
            .create(true)
            .write(true)
            .read(true)
            .open(&part_path)
        {
            Ok(f) => {
                if let Err(e) = f.set_len(total_bytes) {
                    let mut m = self.meta.write();
                    m.state = "error".to_string();
                    m.error = Some(format!("Gagal alokasi file: {e}"));
                    return;
                }
                Arc::new(f)
            }
            Err(e) => {
                let mut m = self.meta.write();
                m.state = "error".to_string();
                m.error = Some(format!("Gagal membuat file part: {e}"));
                return;
            }
        };

        // Speed sampler task
        let speed_task_self = Arc::clone(&self);
        let speed_token = token.clone();
        let speed_handle = tokio::spawn(async move {
            let mut last_bytes = speed_task_self.downloaded_bytes.load(Ordering::Relaxed);
            let mut last_ts = Instant::now();
            loop {
                tokio::select! {
                    _ = speed_token.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {
                        let now_bytes = speed_task_self.downloaded_bytes.load(Ordering::Relaxed);
                        let elapsed = last_ts.elapsed().as_secs_f64().max(0.05);
                        let delta = now_bytes.saturating_sub(last_bytes);
                        speed_task_self.speed_bps.store((delta as f64 / elapsed) as u64, Ordering::Relaxed);
                        last_bytes = now_bytes;
                        last_ts = Instant::now();
                    }
                }
            }
        });

        // Spawn N concurrent workers with dynamic work-stealing loop
        let worker_count = max_segments.clamp(1, 16);
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let task_ref = Arc::clone(&self);
            let cli = client.clone();
            let file_ref = Arc::clone(&file);
            let w_token = token.clone();
            let w_ref = referer.clone();
            let w_cookie = cookie.clone();

            handles.push(tokio::spawn(async move {
                loop {
                    if w_token.is_cancelled() {
                        break;
                    }
                    let Some(seg_idx) = task_ref.claim_or_steal_segment() else {
                        break;
                    };

                    task_ref.active_workers.fetch_add(1, Ordering::Relaxed);
                    let res = task_ref
                        .download_segment_loop(
                            &cli,
                            &file_ref,
                            seg_idx,
                            w_ref.as_deref(),
                            w_cookie.as_deref(),
                            &w_token,
                        )
                        .await;
                    task_ref.active_workers.fetch_sub(1, Ordering::Relaxed);

                    if let Err(err_msg) = res {
                        if !w_token.is_cancelled() {
                            // Release segment so retry or resume can pick it up
                            let mut segs = task_ref.segments.lock();
                            if let Some(s) = segs.get_mut(seg_idx) {
                                s.assigned = false;
                            }
                            let mut m = task_ref.meta.write();
                            m.error = Some(err_msg);
                        }
                        break;
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }
        speed_handle.abort();
        drop(file);
        self.speed_bps.store(0, Ordering::Relaxed);

        if token.is_cancelled() {
            return;
        }

        let all_done = {
            let segs = self.segments.lock();
            !segs.is_empty() && segs.iter().all(|s| s.done || s.current >= s.end)
        };

        if all_done {
            if let Err(e) = fs::rename(&part_path, &final_path) {
                // Fallback copy+remove if rename across volumes fails
                if fs::copy(&part_path, &final_path).is_ok() {
                    let _ = fs::remove_file(&part_path);
                } else {
                    let mut m = self.meta.write();
                    m.state = "error".to_string();
                    m.error = Some(format!("Gagal finalisasi file: {e}"));
                    return;
                }
            }
            self.downloaded_bytes.store(total_bytes, Ordering::Relaxed);
            let mut m = self.meta.write();
            m.state = "completed".to_string();
            m.error = None;
        } else {
            let mut m = self.meta.write();
            if m.state != "paused" {
                m.state = "error".to_string();
                if m.error.is_none() {
                    m.error = Some("Sebagian segmen terputus — klik Resume untuk melanjutkan".into());
                }
            }
        }
    }

    /// Either claims an unassigned unfinished segment, or performs **IDM Dynamic Work Stealing**:
    /// splits the active segment with the largest remaining tail in half!
    fn claim_or_steal_segment(&self) -> Option<usize> {
        let mut segs = self.segments.lock();

        // 1. First look for any unassigned unfinished segment
        if let Some((idx, seg)) = segs
            .iter_mut()
            .enumerate()
            .find(|(_, s)| !s.done && !s.assigned && s.current < s.end)
        {
            seg.assigned = true;
            return Some(idx);
        }

        // 2. Dynamic Work Stealing: find the slowest/largest remaining segment (>= 512 KB left)
        let victim = segs
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.done && s.end > s.current)
            .max_by_key(|(_, s)| s.end - s.current)
            .map(|(idx, s)| (idx, s.end - s.current));

        if let Some((victim_idx, remaining)) = victim {
            if remaining >= MIN_STEAL_BYTES {
                let new_id = segs.len();
                let victim_seg = &mut segs[victim_idx];
                let old_end = victim_seg.end;
                let mid = victim_seg.current + remaining / 2;
                victim_seg.end = mid;

                segs.push(Segment {
                    id: new_id,
                    start: mid,
                    current: mid,
                    end: old_end,
                    done: false,
                    assigned: true,
                });
                return Some(new_id);
            }
        }

        None
    }

    async fn download_segment_loop(
        &self,
        client: &reqwest::Client,
        file: &File,
        seg_idx: usize,
        referer: Option<&str>,
        cookie: Option<&str>,
        token: &CancellationToken,
    ) -> Result<(), String> {
        let (start_byte, initial_end) = {
            let segs = self.segments.lock();
            let s = &segs[seg_idx];
            if s.current >= s.end {
                return Ok(());
            }
            (s.current, s.end)
        };

        let range_header = format!("bytes={}-{}", start_byte, initial_end - 1);
        let mut req = client.get(&self.url).header(RANGE, range_header);
        if let Some(r) = referer {
            req = req.header(REFERER, r);
        }
        if let Some(c) = cookie {
            req = req.header(COOKIE, c);
        }

        let mut resp = tokio::select! {
            _ = token.cancelled() => return Ok(()),
            r = req.send() => r.map_err(|e| format!("Segmen #{seg_idx}: {e}"))?,
        };

        if !resp.status().is_success() && resp.status().as_u16() != 206 {
            return Err(format!("Segmen #{seg_idx} HTTP {}", resp.status()));
        }

        loop {
            let next_chunk = tokio::select! {
                _ = token.cancelled() => return Ok(()),
                c = resp.chunk() => c.map_err(|e| format!("Stream segmen #{seg_idx}: {e}"))?,
            };

            let Some(chunk) = next_chunk else {
                let mut segs = self.segments.lock();
                if let Some(s) = segs.get_mut(seg_idx) {
                    if s.current >= s.end {
                        s.done = true;
                    }
                }
                break;
            };

            // Determine exact write offset and clamp against dynamically-shrunk `end` (work stealing!)
            let (write_offset, to_write, finished_now) = {
                let mut segs = self.segments.lock();
                let s = &mut segs[seg_idx];
                if s.current >= s.end {
                    s.done = true;
                    (s.current, 0usize, true)
                } else {
                    let allowed = (s.end - s.current) as usize;
                    let len = chunk.len().min(allowed);
                    let offset = s.current;
                    s.current += len as u64;
                    let done = s.current >= s.end;
                    if done {
                        s.done = true;
                    }
                    (offset, len, done)
                }
            };

            if to_write > 0 {
                write_all_at(file, &chunk[..to_write], write_offset)
                    .map_err(|e| format!("Tulis disk gagal: {e}"))?;
                self.downloaded_bytes
                    .fetch_add(to_write as u64, Ordering::Relaxed);
            }

            if finished_now {
                break;
            }
        }

        Ok(())
    }

    async fn run_single_fresh(self: Arc<Self>, client: reqwest::Client, token: CancellationToken) {
        let (referer, cookie) = {
            let m = self.meta.read();
            (m.referer.clone(), m.cookie.clone())
        };
        let mut req = client.get(&self.url);
        if let Some(ref r) = referer {
            req = req.header(REFERER, r);
        }
        if let Some(ref c) = cookie {
            req = req.header(COOKIE, c);
        }
        match tokio::select! {
            _ = token.cancelled() => return,
            r = req.send() => r,
        } {
            Ok(resp) if resp.status().is_success() => self.run_single_stream(resp, token).await,
            Ok(resp) => {
                let mut m = self.meta.write();
                m.state = "error".to_string();
                m.error = Some(format!("HTTP {}", resp.status()));
            }
            Err(e) => {
                let mut m = self.meta.write();
                m.state = "error".to_string();
                m.error = Some(e.to_string());
            }
        }
    }

    async fn run_single_stream(
        self: Arc<Self>,
        mut resp: reqwest::Response,
        token: CancellationToken,
    ) {
        let (part_path, final_path, total_bytes) = {
            let m = self.meta.read();
            (m.part_path.clone(), m.final_path.clone(), m.total_bytes)
        };
        let mut file = match File::create(&part_path) {
            Ok(f) => f,
            Err(e) => {
                let mut m = self.meta.write();
                m.state = "error".to_string();
                m.error = Some(e.to_string());
                return;
            }
        };

        *self.segments.lock() = vec![Segment {
            id: 0,
            start: 0,
            current: 0,
            end: total_bytes,
            done: false,
            assigned: true,
        }];
        self.active_workers.store(1, Ordering::Relaxed);
        let mut last_ts = Instant::now();
        let mut bytes_in_window = 0u64;

        use std::io::Write;
        loop {
            let next = tokio::select! {
                _ = token.cancelled() => {
                    self.active_workers.store(0, Ordering::Relaxed);
                    self.speed_bps.store(0, Ordering::Relaxed);
                    return;
                }
                c = resp.chunk() => c,
            };
            match next {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk) {
                        let mut m = self.meta.write();
                        m.state = "error".to_string();
                        m.error = Some(e.to_string());
                        self.active_workers.store(0, Ordering::Relaxed);
                        return;
                    }
                    let n = chunk.len() as u64;
                    let total_dl = self.downloaded_bytes.fetch_add(n, Ordering::Relaxed) + n;
                    if let Some(s) = self.segments.lock().get_mut(0) {
                        s.current = total_dl;
                        if s.end < total_dl {
                            s.end = total_dl;
                        }
                    }
                    bytes_in_window += n;
                    let elapsed = last_ts.elapsed().as_secs_f64();
                    if elapsed >= 0.4 {
                        self.speed_bps
                            .store((bytes_in_window as f64 / elapsed) as u64, Ordering::Relaxed);
                        bytes_in_window = 0;
                        last_ts = Instant::now();
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let mut m = self.meta.write();
                    m.state = "error".to_string();
                    m.error = Some(e.to_string());
                    self.active_workers.store(0, Ordering::Relaxed);
                    return;
                }
            }
        }

        drop(file);
        self.active_workers.store(0, Ordering::Relaxed);
        self.speed_bps.store(0, Ordering::Relaxed);

        if let Some(s) = self.segments.lock().get_mut(0) {
            s.done = true;
        }
        let _ = fs::rename(&part_path, &final_path).or_else(|_| {
            fs::copy(&part_path, &final_path).map(|_| {
                let _ = fs::remove_file(&part_path);
            })
        });
        let dl = self.downloaded_bytes.load(Ordering::Relaxed);
        let mut m = self.meta.write();
        if m.total_bytes == 0 {
            m.total_bytes = dl;
        }
        m.state = "completed".to_string();
    }
}

#[cfg(windows)]
fn write_all_at(file: &File, mut buf: &[u8], mut offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let written = file.seek_write(buf, offset)?;
        if written == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "zero bytes written",
            ));
        }
        buf = &buf[written..];
        offset += written as u64;
    }
    Ok(())
}

#[cfg(unix)]
fn write_all_at(file: &File, mut buf: &[u8], mut offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        let written = file.write_at(buf, offset)?;
        if written == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "zero bytes written",
            ));
        }
        buf = &buf[written..];
        offset += written as u64;
    }
    Ok(())
}

fn parse_content_range_total(header: &str) -> Option<u64> {
    let slash = header.rfind('/')?;
    header[slash + 1..].trim().parse::<u64>().ok()
}

fn parse_content_disposition(header: &str) -> Option<String> {
    for part in header.split(';') {
        let trimmed = part.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("filename*=") {
            let val = trimmed[10..].trim().trim_matches('"');
            let clean = val.split("''").last().unwrap_or(val);
            if !clean.is_empty() {
                return Some(percent_decode(clean));
            }
        } else if lower.starts_with("filename=") {
            let val = trimmed[9..].trim().trim_matches('"');
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn filename_from_url(raw: &str) -> String {
    Url::parse(raw)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut s| s.rfind(|seg| !seg.is_empty()))
                .map(|s| percent_decode(s))
        })
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("download-{}.bin", now_unix_ms() % 100_000))
}

fn sanitize_filename(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = clean.trim().trim_matches('.');
    if trimmed.is_empty() {
        "download.bin".to_string()
    } else {
        trimmed.chars().take(180).collect()
    }
}

fn unique_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = candidate
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = candidate.extension().and_then(|e| e.to_str());
    for n in 1..10_000 {
        let next = match ext {
            Some(e) => dir.join(format!("{stem} ({n}).{e}")),
            None => dir.join(format!("{stem} ({n})")),
        };
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{}-{}", now_unix_ms(), filename))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_stealing_splits_largest_remaining_segment() {
        let task = HttpDownloadTask {
            id: "test".into(),
            url: "https://example.com/file.bin".into(),
            created_at: 0,
            meta: RwLock::new(TaskMeta {
                name: "file.bin".into(),
                final_path: PathBuf::from("file.bin"),
                part_path: PathBuf::from("file.bin.mbpart"),
                total_bytes: 10 * 1024 * 1024,
                supports_ranges: true,
                state: "downloading".into(),
                error: None,
                referer: None,
                cookie: None,
            }),
            segments: Mutex::new(vec![
                Segment { id: 0, start: 0, current: 5_000_000, end: 5_000_000, done: true, assigned: true },
                Segment { id: 1, start: 5_000_000, current: 6_000_000, end: 10_000_000, done: false, assigned: true },
            ]),
            downloaded_bytes: AtomicU64::new(6_000_000),
            speed_bps: AtomicU64::new(0),
            active_workers: AtomicU32::new(1),
            cancel_token: Mutex::new(CancellationToken::new()),
        };

        let stolen_idx = task.claim_or_steal_segment().expect("should steal half of slow segment");
        let segs = task.segments.lock();
        assert_eq!(stolen_idx, 2);
        assert_eq!(segs[1].end, 8_000_000);
        assert_eq!(segs[2].start, 8_000_000);
        assert_eq!(segs[2].end, 10_000_000);
    }
}
