use crate::browser::adblock::AdBlocker;
use crate::downloader::DownloadManager;
use crate::extensions::ExtensionManager;
use crate::settings::AppSettings;
use parking_lot::RwLock;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Webview};

#[cfg(windows)]
pub fn attach_tab_hooks(
    webview: &Webview,
    tab_id: String,
    app: AppHandle,
    adblock: Arc<AdBlocker>,
    downloads: Arc<DownloadManager>,
    settings: Arc<RwLock<AppSettings>>,
) {
    use crate::downloader::DetectedMediaItem;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_18, ICoreWebView2_2, ICoreWebView2_4, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    };
    use webview2_com::{
        take_pwstr, DownloadStartingEventHandler, GetCookiesCompletedHandler,
        LaunchingExternalUriSchemeEventHandler, WebResourceRequestedEventHandler,
        WebResourceResponseReceivedEventHandler,
    };
    use windows_core::{w, HSTRING, Interface, PCWSTR, PWSTR};

    let _ = webview.with_webview(move |platform| unsafe {
        let controller = platform.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };

        // 1. Native AdBlocker via WebResourceRequested
        let _ = core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);

        let ab_ref = Arc::clone(&adblock);
        let tab_for_ab = tab_id.clone();
        let app_for_ab = app.clone();
        let core2_opt = core.cast::<ICoreWebView2_2>().ok();
        let env_opt = core2_opt.as_ref().and_then(|c2| c2.Environment().ok());

        let mut token_req: i64 = 0;
        let req_handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let Ok(request) = args.Request() else {
                return Ok(());
            };
            let mut uri_raw = PWSTR::null();
            if request.Uri(&mut uri_raw).is_err() {
                return Ok(());
            }
            let req_url = take_pwstr(uri_raw);

            let page_url = sender
                .and_then(|s| {
                    let mut src = PWSTR::null();
                    s.Source(&mut src).ok().map(|_| take_pwstr(src))
                })
                .unwrap_or_default();

            if ab_ref.should_block(&req_url, &page_url) {
                if let Some(ref env) = env_opt {
                    if let Ok(resp) =
                        env.CreateWebResourceResponse(None, 403, w!("Blocked by Mash Brows"), w!(""))
                    {
                        let _ = args.SetResponse(&resp);
                        let tab_count = ab_ref.record_block(&tab_for_ab);
                        let _ = app_for_ab.emit(
                            "adblock-hit",
                            serde_json::json!({
                                "tabId": tab_for_ab,
                                "tabCount": tab_count,
                                "totalCount": ab_ref.total_blocked()
                            }),
                        );
                    }
                }
            }
            Ok(())
        }));
        let _ = core.add_WebResourceRequested(&req_handler, &mut token_req);

        // 2. Native Magnet Protocol Interceptor via ICoreWebView2_18::add_LaunchingExternalUriScheme
        if let Ok(core18) = core.cast::<ICoreWebView2_18>() {
            let dl_mag = Arc::clone(&downloads);
            let app_mag = app.clone();
            let mut token_ext: i64 = 0;

            let ext_handler = LaunchingExternalUriSchemeEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut uri_raw = PWSTR::null();
                if args.Uri(&mut uri_raw).is_err() {
                    return Ok(());
                }
                let uri = take_pwstr(uri_raw);
                if uri.to_ascii_lowercase().starts_with("magnet:") {
                    let _ = args.SetCancel(true);
                    let referer = sender.and_then(|s| {
                        let mut src = PWSTR::null();
                        s.Source(&mut src).ok().map(|_| take_pwstr(src))
                    });
                    let prompt = dl_mag.create_prompt(
                        uri,
                        None,
                        0,
                        Some("application/x-bittorrent".into()),
                        referer,
                        None,
                    );
                    let _ = app_mag.emit("download-prompt", &prompt);
                }
                Ok(())
            }));
            let _ = core18.add_LaunchingExternalUriScheme(&ext_handler, &mut token_ext);
        }

        // 3. Native IDM-style Download Interceptor + Async WebView2 Cookie Harvesting
        if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
            let dl_ref = Arc::clone(&downloads);
            let set_ref = Arc::clone(&settings);
            let app_for_dl = app.clone();
            let cookie_mgr_opt = core2_opt.as_ref().and_then(|c2| c2.CookieManager().ok());
            let mut token_dl: i64 = 0;

            let dl_handler = DownloadStartingEventHandler::create(Box::new(move |sender, args| {
                if !set_ref.read().intercept_downloads {
                    return Ok(());
                }
                let Some(args) = args else {
                    return Ok(());
                };
                let Ok(op) = args.DownloadOperation() else {
                    return Ok(());
                };
                let mut uri_raw = PWSTR::null();
                if op.Uri(&mut uri_raw).is_err() {
                    return Ok(());
                }
                let uri = take_pwstr(uri_raw);

                // Let browser handle client-generated blob:/data: natively
                if uri.starts_with("blob:") || uri.starts_with("data:") {
                    return Ok(());
                }

                let mut path_raw = PWSTR::null();
                let filename_hint = if args.ResultFilePath(&mut path_raw).is_ok() {
                    let full = take_pwstr(path_raw);
                    std::path::Path::new(&full)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                } else {
                    None
                };

                let mut mime_raw = PWSTR::null();
                let mime = if op.MimeType(&mut mime_raw).is_ok() {
                    Some(take_pwstr(mime_raw))
                } else {
                    None
                };

                let mut total_i64: i64 = 0;
                let total_bytes = if op.TotalBytesToReceive(&mut total_i64).is_ok() && total_i64 > 0 {
                    total_i64 as u64
                } else {
                    0
                };

                let referer = sender.and_then(|s| {
                    let mut src = PWSTR::null();
                    s.Source(&mut src).ok().map(|_| take_pwstr(src))
                });

                // Cancel built-in Edge download and present IDM-style confirmation with session cookies
                let _ = args.SetCancel(true);
                let _ = args.SetHandled(true);

                if let Some(ref cm) = cookie_mgr_opt {
                    let dl_c = Arc::clone(&dl_ref);
                    let app_c = app_for_dl.clone();
                    let uri_h = HSTRING::from(&uri);
                    let uri_cl = uri.clone();
                    let fname_cl = filename_hint.clone();
                    let mime_cl = mime.clone();
                    let ref_cl = referer.clone();

                    let cookie_handler = GetCookiesCompletedHandler::create(Box::new(move |hr, list_opt| {
                        let mut cookie_header = String::new();
                        if hr.is_ok() {
                            if let Some(list) = list_opt {
                                let mut count: u32 = 0;
                                if list.Count(&mut count).is_ok() {
                                    let mut parts = Vec::with_capacity(count as usize);
                                    for i in 0..count {
                                        if let Ok(ck) = list.GetValueAtIndex(i) {
                                            let mut n_raw = PWSTR::null();
                                            let mut v_raw = PWSTR::null();
                                            if ck.Name(&mut n_raw).is_ok() && ck.Value(&mut v_raw).is_ok() {
                                                let n = take_pwstr(n_raw);
                                                let v = take_pwstr(v_raw);
                                                if !n.is_empty() {
                                                    parts.push(format!("{n}={v}"));
                                                }
                                            }
                                        }
                                    }
                                    cookie_header = parts.join("; ");
                                }
                            }
                        }
                        let cookie_opt = if cookie_header.is_empty() {
                            None
                        } else {
                            Some(cookie_header)
                        };
                        let prompt = dl_c.create_prompt(
                            uri_cl.clone(),
                            fname_cl.clone(),
                            total_bytes,
                            mime_cl.clone(),
                            ref_cl.clone(),
                            cookie_opt,
                        );
                        let _ = app_c.emit("download-prompt", &prompt);
                        Ok(())
                    }));
                    if cm.GetCookies(PCWSTR(uri_h.as_ptr()), &cookie_handler).is_ok() {
                        return Ok(());
                    }
                }

                // Fallback if CookieManager unavailable
                let prompt = dl_ref.create_prompt(uri, filename_hint, total_bytes, mime, referer, None);
                let _ = app_for_dl.emit("download-prompt", &prompt);
                Ok(())
            }));
            let _ = core4.add_DownloadStarting(&dl_handler, &mut token_dl);
        }

        // 4. Native Media & File Response Sniffer via ICoreWebView2_2::add_WebResourceResponseReceived
        if let Some(ref core2) = core2_opt {
            let dl_sniff = Arc::clone(&downloads);
            let app_sniff = app.clone();
            let tab_sniff = tab_id.clone();
            let mut token_resp: i64 = 0;

            let resp_handler = WebResourceResponseReceivedEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let (Ok(req), Ok(resp)) = (args.Request(), args.Response()) else {
                    return Ok(());
                };
                let mut status: i32 = 0;
                if resp.StatusCode(&mut status).is_err() || (status != 200 && status != 206) {
                    return Ok(());
                }
                let mut uri_raw = PWSTR::null();
                if req.Uri(&mut uri_raw).is_err() {
                    return Ok(());
                }
                let uri = take_pwstr(uri_raw);
                if !uri.starts_with("http://") && !uri.starts_with("https://") {
                    return Ok(());
                }

                let Ok(headers) = resp.Headers() else {
                    return Ok(());
                };
                let read_hdr = |name: PCWSTR| -> String {
                    let mut val = PWSTR::null();
                    if headers.GetHeader(name, &mut val).is_ok() {
                        take_pwstr(val)
                    } else {
                        String::new()
                    }
                };
                let content_type = read_hdr(w!("content-type")).to_ascii_lowercase();
                let content_disp = read_hdr(w!("content-disposition"));
                let size_bytes = read_hdr(w!("content-length"))
                    .trim()
                    .parse::<u64>()
                    .unwrap_or(0);

                let lower_uri = uri.to_ascii_lowercase();
                let is_torrent = content_type.contains("bittorrent")
                    || lower_uri.ends_with(".torrent")
                    || lower_uri.contains(".torrent?");
                let is_video = content_type.starts_with("video/mp4")
                    || content_type.starts_with("video/webm")
                    || content_type.starts_with("video/x-matroska")
                    || lower_uri.ends_with(".mp4")
                    || lower_uri.ends_with(".webm")
                    || lower_uri.ends_with(".mkv");
                let is_audio = content_type.starts_with("audio/mpeg")
                    || content_type.starts_with("audio/mp4")
                    || content_type.starts_with("audio/flac")
                    || lower_uri.ends_with(".mp3")
                    || lower_uri.ends_with(".flac");
                let is_doc = content_type.contains("application/pdf") || lower_uri.ends_with(".pdf");
                let is_attach = content_disp.to_ascii_lowercase().contains("attachment");

                if !(is_torrent || is_video || is_audio || is_doc || is_attach) {
                    return Ok(());
                }
                // Filter out tiny audio/video probe chunks (< 48 KB), but always allow .torrent files
                if !is_torrent && size_bytes > 0 && size_bytes < 48 * 1024 {
                    return Ok(());
                }

                let kind = if is_torrent {
                    "torrent"
                } else if is_video {
                    "video"
                } else if is_audio {
                    "audio"
                } else if is_doc {
                    "document"
                } else {
                    "file"
                };

                let filename = url::Url::parse(&uri)
                    .ok()
                    .and_then(|u| {
                        u.path_segments()
                            .and_then(|mut s| s.rfind(|seg| !seg.is_empty()))
                            .map(|s| s.to_string())
                    })
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("media.{kind}"));

                let referer = sender.and_then(|s| {
                    let mut src = PWSTR::null();
                    s.Source(&mut src).ok().map(|_| take_pwstr(src))
                });

                let count = dl_sniff.record_detected_media(
                    &tab_sniff,
                    DetectedMediaItem {
                        url: uri,
                        filename,
                        mime: content_type,
                        size_bytes,
                        referer,
                        kind: kind.into(),
                    },
                );
                let _ = app_sniff.emit(
                    "media-detected",
                    serde_json::json!({
                        "tabId": tab_sniff,
                        "count": count
                    }),
                );
                Ok(())
            }));
            let _ = core2.add_WebResourceResponseReceived(&resp_handler, &mut token_resp);
        }
    });
}

#[cfg(not(windows))]
pub fn attach_tab_hooks(
    _webview: &Webview,
    _tab_id: String,
    _app: AppHandle,
    _adblock: Arc<AdBlocker>,
    _downloads: Arc<DownloadManager>,
    _settings: Arc<RwLock<AppSettings>>,
) {
}

/// Hot-load an unpacked Chrome extension directory into the live WebView2 profile on Windows.
#[cfg(windows)]
pub fn load_extension_into_webview(
    webview: &Webview,
    ext_id: String,
    ext_path: String,
    ext_manager: Arc<ExtensionManager>,
    app: AppHandle,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Profile7, ICoreWebView2_13};
    use webview2_com::{take_pwstr, ProfileAddBrowserExtensionCompletedHandler};
    use windows_core::{HSTRING, Interface, PCWSTR, PWSTR};

    let _ = webview.with_webview(move |platform| unsafe {
        let controller = platform.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        let Ok(core13) = core.cast::<ICoreWebView2_13>() else {
            return;
        };
        let Ok(profile) = core13.Profile() else {
            return;
        };
        let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
            return;
        };

        let path_h = HSTRING::from(&ext_path);
        let mgr_ref = Arc::clone(&ext_manager);
        let app_ref = app.clone();
        let local_id = ext_id.clone();

        let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
            move |hr, ext_opt| {
                if hr.is_ok() {
                    if let Some(ext) = ext_opt {
                        let mut id_raw = PWSTR::null();
                        if ext.Id(&mut id_raw).is_ok() {
                            let wv_id = take_pwstr(id_raw);
                            mgr_ref.set_webview_id(&local_id, wv_id);
                            let _ = app_ref.emit("extensions-updated", mgr_ref.list());
                        }
                    }
                }
                Ok(())
            },
        ));
        let _ = profile7.AddBrowserExtension(PCWSTR(path_h.as_ptr()), &handler);
    });
}

#[cfg(not(windows))]
pub fn load_extension_into_webview(
    _webview: &Webview,
    _ext_id: String,
    _ext_path: String,
    _ext_manager: Arc<ExtensionManager>,
    _app: AppHandle,
) {
}

/// Set WebView2 Memory Usage Target Level (LOW shrinks V8/Blink RAM on background & chrome views).
#[cfg(windows)]
pub fn set_memory_usage_low(webview: &Webview, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;

    let _ = webview.with_webview(move |platform| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else {
            return;
        };
        if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
            let level = if low {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            let _ = core19.SetMemoryUsageTargetLevel(level);
        }
    });
}

#[cfg(not(windows))]
pub fn set_memory_usage_low(_webview: &Webview, _low: bool) {}

/// Suspend a hidden background WebView2 tab (0% CPU + OS reclaims renderer working-set RAM).
#[cfg(windows)]
pub fn suspend_webview(webview: &Webview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    };
    use webview2_com::TrySuspendCompletedHandler;
    use windows_core::Interface;

    let _ = webview.with_webview(move |platform| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else {
            return;
        };
        if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
            let _ = core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
        if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
            let handler = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
            let _ = core3.TrySuspend(&handler);
        }
    });
}

#[cfg(not(windows))]
pub fn suspend_webview(_webview: &Webview) {}

/// Resume a sleeping WebView2 tab immediately when the user switches back to it.
#[cfg(windows)]
pub fn resume_webview(webview: &Webview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;

    let _ = webview.with_webview(move |platform| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else {
            return;
        };
        if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
            let _ = core3.Resume();
        }
        if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
            let _ = core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
        }
    });
}

#[cfg(not(windows))]
pub fn resume_webview(_webview: &Webview) {}
