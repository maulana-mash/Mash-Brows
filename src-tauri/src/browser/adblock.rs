use parking_lot::RwLock;
use std::collections::{HashMap, HashSet};
use url::Url;

/// Built-in high-signal ad & tracker domain blocklist (compact, zero-overhead matching).
const DEFAULT_BLOCKED_DOMAINS: &[&str] = &[
    // Major ad networks
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "tpc.googlesyndication.com",
    "adnxs.com",
    "adsrvr.org",
    "advertising.com",
    "amazon-adsystem.com",
    "criteo.com",
    "criteo.net",
    "outbrain.com",
    "taboola.com",
    "mgid.com",
    "revcontent.com",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "casalemedia.com",
    "indexww.com",
    "sharethrough.com",
    "33across.com",
    "media.net",
    "adform.net",
    "adroll.com",
    "bidswitch.net",
    "lijit.com",
    "smartadserver.com",
    "yieldmo.com",
    "teads.tv",
    "spotxchange.com",
    "moatads.com",
    "doubleverify.com",
    "adsafeprotected.com",
    "popads.net",
    "popcash.net",
    "propellerads.com",
    "adsterra.com",
    "exoclick.com",
    "juicyads.com",
    "trafficjunky.net",
    "hilltopads.net",
    "onclickalgo.com",
    "monetag.com",
    // Trackers & telemetry
    "google-analytics.com",
    "googletagmanager.com",
    "analytics.google.com",
    "connect.facebook.net",
    "pixel.facebook.com",
    "an.facebook.com",
    "ads-twitter.com",
    "analytics.twitter.com",
    "ads.tiktok.com",
    "analytics.tiktok.com",
    "ads.linkedin.com",
    "px.ads.linkedin.com",
    "bat.bing.com",
    "clarity.ms",
    "hotjar.com",
    "hotjar.io",
    "fullstory.com",
    "mixpanel.com",
    "segment.io",
    "segment.com",
    "amplitude.com",
    "branch.io",
    "appsflyer.com",
    "adjust.com",
    "scorecardresearch.com",
    "quantserve.com",
    "demdex.net",
    "omtrdc.net",
    "bluekai.com",
    "krxd.net",
    "eyeota.net",
    "rlcdn.com",
    "tapad.com",
    "addthis.com",
    "sharethis.com",
    "newrelic.com",
    "nr-data.net",
    "bugsnag.com",
    "sentry.io",
    "chartbeat.com",
    "chartbeat.net",
    "parsely.com",
    "crazyegg.com",
    "mouseflow.com",
    "luckyorange.com",
    "yandex.ru",
    "mc.yandex.ru",
    "an.yandex.ru",
];

const BLOCKED_URL_PATTERNS: &[&str] = &[
    "/pagead/",
    "/adview?",
    "/adserver/",
    "/ads/js/",
    "/ads.js",
    "/adsbygoogle",
    "/gtag/js",
    "/prebid.js",
    "/popunder",
    "doubleclick.net/gampad",
    "youtube.com/api/stats/ads",
    "youtube.com/pagead/",
    "youtube.com/ptracking",
];

pub struct AdBlocker {
    enabled: RwLock<bool>,
    blocked_domains: RwLock<HashSet<String>>,
    whitelist: RwLock<HashSet<String>>,
    tab_counts: RwLock<HashMap<String, u64>>,
    total_blocked: RwLock<u64>,
}

impl AdBlocker {
    pub fn new(enabled: bool, whitelist: &[String]) -> Self {
        let domains: HashSet<String> = DEFAULT_BLOCKED_DOMAINS
            .iter()
            .map(|d| (*d).to_string())
            .collect();
        let wl: HashSet<String> = whitelist
            .iter()
            .map(|d| normalize_host(d))
            .filter(|d| !d.is_empty())
            .collect();
        Self {
            enabled: RwLock::new(enabled),
            blocked_domains: RwLock::new(domains),
            whitelist: RwLock::new(wl),
            tab_counts: RwLock::new(HashMap::new()),
            total_blocked: RwLock::new(0),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        *self.enabled.write() = enabled;
    }

    pub fn is_enabled(&self) -> bool {
        *self.enabled.read()
    }

    pub fn set_whitelist(&self, hosts: &[String]) {
        let mut wl = self.whitelist.write();
        wl.clear();
        for h in hosts {
            let norm = normalize_host(h);
            if !norm.is_empty() {
                wl.insert(norm);
            }
        }
    }

    pub fn toggle_whitelist(&self, host: &str) -> (bool, Vec<String>) {
        let norm = normalize_host(host);
        let mut wl = self.whitelist.write();
        let now_whitelisted = if wl.contains(&norm) {
            wl.remove(&norm);
            false
        } else if !norm.is_empty() {
            wl.insert(norm);
            true
        } else {
            false
        };
        let mut list: Vec<String> = wl.iter().cloned().collect();
        list.sort();
        (now_whitelisted, list)
    }

    pub fn is_whitelisted(&self, page_url: &str) -> bool {
        let Some(host) = extract_host(page_url) else {
            return false;
        };
        let wl = self.whitelist.read();
        domain_matches_set(&host, &wl)
    }

    /// Returns true if `request_url` should be blocked when loaded on `page_url`.
    pub fn should_block(&self, request_url: &str, page_url: &str) -> bool {
        if !*self.enabled.read() {
            return false;
        }
        // Never block top-level internal pages or localhost/loopback dev servers
        if request_url.starts_with("http://localhost")
            || request_url.starts_with("http://127.0.0.1")
            || request_url.starts_with("chrome-extension://")
            || request_url.starts_with("mash://")
            || request_url.starts_with("data:")
            || request_url.starts_with("blob:")
        {
            return false;
        }

        if let Some(page_host) = extract_host(page_url) {
            let wl = self.whitelist.read();
            if domain_matches_set(&page_host, &wl) {
                return false;
            }
        }

        let Some(req_host) = extract_host(request_url) else {
            return false;
        };

        // Never block top-level navigation to the exact same host as the page itself
        let domains = self.blocked_domains.read();
        if domain_matches_set(&req_host, &domains) {
            return true;
        }

        let lower = request_url.to_ascii_lowercase();
        BLOCKED_URL_PATTERNS.iter().any(|p| lower.contains(p))
    }

    pub fn record_block(&self, tab_id: &str) -> u64 {
        *self.total_blocked.write() += 1;
        let mut counts = self.tab_counts.write();
        let entry = counts.entry(tab_id.to_string()).or_insert(0);
        *entry += 1;
        *entry
    }

    pub fn reset_tab(&self, tab_id: &str) {
        self.tab_counts.write().insert(tab_id.to_string(), 0);
    }

    pub fn remove_tab(&self, tab_id: &str) {
        self.tab_counts.write().remove(tab_id);
    }

    pub fn tab_count(&self, tab_id: &str) -> u64 {
        *self.tab_counts.read().get(tab_id).unwrap_or(&0)
    }

    pub fn total_blocked(&self) -> u64 {
        *self.total_blocked.read()
    }
}

pub fn extract_host(raw: &str) -> Option<String> {
    Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(normalize_host))
}

fn normalize_host(h: &str) -> String {
    h.trim()
        .trim_start_matches("www.")
        .to_ascii_lowercase()
}

fn domain_matches_set(host: &str, set: &HashSet<String>) -> bool {
    if set.contains(host) {
        return true;
    }
    let mut slice = host;
    while let Some(pos) = slice.find('.') {
        slice = &slice[pos + 1..];
        if set.contains(slice) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_known_ad_domains_and_respects_whitelist() {
        let ab = AdBlocker::new(true, &[]);
        assert!(ab.should_block(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://example.com/article"
        ));
        assert!(ab.should_block(
            "https://sub.doubleclick.net/pixel",
            "https://example.com/article"
        ));
        assert!(!ab.should_block(
            "https://github.com/rust-lang/rust",
            "https://github.com"
        ));

        let (whitelisted, _) = ab.toggle_whitelist("example.com");
        assert!(whitelisted);
        assert!(!ab.should_block(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://www.example.com/article"
        ));
    }
}
