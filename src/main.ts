import {
  api,
  type AdblockStatus,
  type AiConnectionCheck,
  type AppSettings,
  type ChatMessage,
  type ChromeProfileSummary,
  type DetectedMediaItem,
  type DownloadItem,
  type DownloadPromptView,
  type DownloadsSnapshot,
  type ExtensionInfo,
  type PublicIpInfo,
  type TabInfo,
  type VpnStatus,
} from "./api";
import { ICONS } from "./icons";
import mashBrowsLogo from "./assets/mash-brow-icon.png";

type DrawerKind = null | "ai" | "downloads" | "vpn";

interface AppState {
  tabs: TabInfo[];
  downloads: DownloadsSnapshot;
  extensions: ExtensionInfo[];
  chromeProfiles: ChromeProfileSummary[];
  extImportBusy: boolean;
  settings: AppSettings | null;
  adblock: AdblockStatus;
  vpn: VpnStatus | null;
  ipInfo: PublicIpInfo | null;
  ipChecking: boolean;
  drawer: DrawerKind;
  chatMessages: ChatMessage[];
  chatBusy: boolean;
  includePageContext: boolean;
  geminiModels: string[];
  ollamaModels: string[];
  openaiModels: string[];
  aiCheckResult: AiConnectionCheck | null;
  aiCheckBusy: boolean;
  pendingPrompt: DownloadPromptView | null;
  detectedMedia: DetectedMediaItem[];
}

const state: AppState = {
  tabs: [],
  downloads: { items: [], totalSpeedBps: 0, activeCount: 0 },
  extensions: [],
  chromeProfiles: [],
  extImportBusy: false,
  settings: null,
  adblock: { enabled: true, totalBlocked: 0, activeWhitelisted: false, activeHost: null },
  vpn: null,
  ipInfo: null,
  ipChecking: false,
  drawer: null,
  chatMessages: [],
  chatBusy: false,
  includePageContext: true,
  geminiModels: [],
  ollamaModels: [],
  openaiModels: [],
  aiCheckResult: null,
  aiCheckBusy: false,
  pendingPrompt: null,
  detectedMedia: [],
};

const QUICK_SITES = [
  { name: "Google", host: "google.com", url: "https://www.google.com" },
  { name: "GitHub", host: "github.com", url: "https://github.com" },
  { name: "YouTube", host: "youtube.com", url: "https://www.youtube.com" },
  { name: "Wikipedia", host: "wikipedia.org", url: "https://id.wikipedia.org" },
  { name: "DuckDuckGo", host: "duckduckgo.com", url: "https://duckduckgo.com" },
  { name: "MDN Docs", host: "developer.mozilla.org", url: "https://developer.mozilla.org" },
];

// DOM refs
const elTabsList = document.getElementById("tabs-list")!;
const elOmniboxForm = document.getElementById("omnibox-form") as HTMLFormElement;
const elOmniboxInput = document.getElementById("omnibox-input") as HTMLInputElement;
const elShieldBtn = document.getElementById("btn-shield")!;
const elShieldIcon = document.getElementById("shield-icon")!;
const elShieldCount = document.getElementById("shield-count")!;
const elDownloadsBtn = document.getElementById("btn-downloads")!;
const elDownloadsSpeed = document.getElementById("downloads-speed-label")!;
const elVpnBtn = document.getElementById("btn-vpn")!;
const elExtensionsBtn = document.getElementById("btn-extensions")!;
const elAiBtn = document.getElementById("btn-ai")!;
const elSettingsBtn = document.getElementById("btn-settings")!;
const elStage = document.getElementById("internal-stage")!;
const elDrawer = document.getElementById("side-drawer")!;
const elToastStack = document.getElementById("toast-stack")!;

function esc(s: string): string {
  return s
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

/** Safe lightweight Markdown renderer for Copilot messages (HTML-escaped first). */
function renderMarkdown(raw: string): string {
  const clean = raw.trim();
  if (!clean) return "";

  const codeBlocks: string[] = [];
  let text = clean.replace(/```([\w-]*)\n([\s\S]*?)```/g, (_m, _lang, code) => {
    const idx = codeBlocks.length;
    codeBlocks.push(`<pre><code>${esc(code.trimEnd())}</code></pre>`);
    return `@@CODEBLOCK_${idx}@@`;
  });

  text = esc(text);
  text = text.replace(/`([^`\n]+)`/g, "<code>$1</code>");
  text = text.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
  text = text.replace(/(^|[^*])\*([^*\n]+)\*/g, "$1<em>$2</em>");

  const lines = text.split(/\r?\n/);
  const html: string[] = [];
  let inList = false;

  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed) {
      if (inList) {
        html.push("</ul>");
        inList = false;
      }
      continue;
    }
    const cbMatch = trimmed.match(/^@@CODEBLOCK_(\d+)@@$/);
    if (cbMatch) {
      if (inList) {
        html.push("</ul>");
        inList = false;
      }
      html.push(codeBlocks[Number(cbMatch[1])]);
      continue;
    }
    const listMatch = trimmed.match(/^[-*•]\s+(.+)$/);
    if (listMatch) {
      if (!inList) {
        html.push("<ul>");
        inList = true;
      }
      html.push(`<li>${listMatch[1]}</li>`);
      continue;
    }
    if (inList) {
      html.push("</ul>");
      inList = false;
    }
    html.push(`<p>${trimmed}</p>`);
  }
  if (inList) html.push("</ul>");

  return html.join("");
}

function fmtBytes(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let idx = 0;
  let val = n;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

function fmtSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "0 B/s";
  return `${fmtBytes(bps)}/s`;
}

function activeTab(): TabInfo | undefined {
  return state.tabs.find((t) => t.active);
}

function showToast(message: string) {
  const item = document.createElement("div");
  item.className = "toast-item";
  item.innerHTML = `${ICONS.download}<span>${esc(message)}</span>`;
  elToastStack.appendChild(item);
  setTimeout(() => {
    item.style.opacity = "0";
    item.style.transform = "translateY(6px)";
    item.style.transition = "opacity 140ms ease-out, transform 140ms ease-out";
    setTimeout(() => item.remove(), 160);
  }, 3400);
}

function applyTheme(theme: "dark" | "light") {
  document.documentElement.setAttribute("data-theme", theme === "light" ? "light" : "dark");
}

// ---------------------------------------------------------------------------
// Static Chrome Icons & Topbar Listeners
// ---------------------------------------------------------------------------

function mountChromeIcons() {
  document.getElementById("btn-new-tab")!.innerHTML = ICONS.plus;
  document.getElementById("win-min")!.innerHTML = ICONS.winMin;
  document.getElementById("win-max")!.innerHTML = ICONS.winMax;
  document.getElementById("win-close")!.innerHTML = ICONS.winClose;
  document.getElementById("btn-back")!.innerHTML = ICONS.back;
  document.getElementById("btn-forward")!.innerHTML = ICONS.forward;
  document.getElementById("btn-reload")!.innerHTML = ICONS.reload;
  document.getElementById("btn-devtools")!.innerHTML = ICONS.code;
  document.getElementById("downloads-icon")!.innerHTML = ICONS.download;
  elVpnBtn.innerHTML = ICONS.vpn;
  elExtensionsBtn.innerHTML = ICONS.puzzle;
  document.getElementById("ai-icon")!.innerHTML = ICONS.copilot;
  elSettingsBtn.innerHTML = ICONS.settings;
  elShieldIcon.innerHTML = ICONS.shield;
}

function bindChromeEvents() {
  document.getElementById("win-min")!.addEventListener("click", () => api.minimizeWindow());
  document.getElementById("win-max")!.addEventListener("click", () => api.toggleMaximizeWindow());
  document.getElementById("win-close")!.addEventListener("click", () => api.closeWindow());

  document.getElementById("btn-new-tab")!.addEventListener("click", () => {
    api.createTab("mash://newtab", true);
  });

  document.getElementById("btn-back")!.addEventListener("click", () => api.goBack());
  document.getElementById("btn-forward")!.addEventListener("click", () => api.goForward());
  document.getElementById("btn-reload")!.addEventListener("click", () => api.reloadTab());
  document.getElementById("btn-devtools")!.addEventListener("click", () => api.openDevtools());

  elOmniboxForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const val = elOmniboxInput.value.trim();
    if (!val) return;
    await api.navigateTab(val);
    elOmniboxInput.blur();
  });

  elOmniboxInput.addEventListener("focus", () => {
    elOmniboxInput.select();
  });

  elShieldBtn.addEventListener("click", async () => {
    const tab = activeTab();
    if (!tab || tab.isInternal) {
      await openOrActivateInternal("mash://settings");
      return;
    }
    try {
      const host = new URL(tab.url).hostname.replace(/^www\./, "");
      const whitelisted = await api.toggleSiteWhitelist(host);
      state.adblock = await api.getAdblockStatus();
      renderShield();
      showToast(
        whitelisted
          ? `AdBlocker dijeda untuk ${host}`
          : `AdBlocker aktif kembali untuk ${host}`
      );
      await api.reloadTab();
    } catch {
      await openOrActivateInternal("mash://settings");
    }
  });

  elDownloadsBtn.addEventListener("click", () => toggleDrawer("downloads"));
  elVpnBtn.addEventListener("click", () => {
    toggleDrawer("vpn");
    if (state.drawer === "vpn") {
      api.getVpnStatus().then((v) => {
        state.vpn = v;
        if (state.drawer === "vpn") renderDrawer();
      });
    }
  });
  elAiBtn.addEventListener("click", () => toggleDrawer("ai"));
  elExtensionsBtn.addEventListener("click", () => openOrActivateInternal("mash://extensions"));
  elSettingsBtn.addEventListener("click", () => openOrActivateInternal("mash://settings"));

  // Global keyboard shortcuts (including Escape to close active drawer/dialog)
  window.addEventListener("keydown", (e) => {
    const ctrl = e.ctrlKey || e.metaKey;
    if (e.key === "Escape" && state.drawer !== null) {
      e.preventDefault();
      const trigger =
        state.drawer === "ai"
          ? elAiBtn
          : state.drawer === "downloads"
          ? elDownloadsBtn
          : elVpnBtn;
      toggleDrawer(state.drawer);
      trigger.focus();
      return;
    }
    if (ctrl && e.key.toLowerCase() === "t") {
      e.preventDefault();
      api.createTab("mash://newtab", true);
    } else if (ctrl && e.key.toLowerCase() === "w") {
      e.preventDefault();
      const t = activeTab();
      if (t) api.closeTab(t.id);
    } else if (ctrl && e.key.toLowerCase() === "l") {
      e.preventDefault();
      elOmniboxInput.focus();
      elOmniboxInput.select();
    } else if (ctrl && e.key.toLowerCase() === "r") {
      e.preventDefault();
      api.reloadTab();
    } else if (ctrl && e.key.toLowerCase() === "j") {
      e.preventDefault();
      toggleDrawer("downloads");
    } else if (ctrl && e.shiftKey && e.key.toLowerCase() === "a") {
      e.preventDefault();
      toggleDrawer("ai");
    } else if (e.key === "F12") {
      e.preventDefault();
      api.openDevtools();
    } else if (e.altKey && e.key === "ArrowLeft") {
      e.preventDefault();
      api.goBack();
    } else if (e.altKey && e.key === "ArrowRight") {
      e.preventDefault();
      api.goForward();
    }
  });
}

async function openOrActivateInternal(url: string) {
  const existing = state.tabs.find((t) => t.url === url);
  if (existing) {
    await api.activateTab(existing.id);
  } else {
    await api.createTab(url, true);
  }
}

function toggleDrawer(kind: Exclude<DrawerKind, null>) {
  state.drawer = state.drawer === kind ? null : kind;
  elDrawer.classList.toggle("hidden", state.drawer === null);
  elAiBtn.classList.toggle("active", state.drawer === "ai");
  elDownloadsBtn.classList.toggle("active", state.drawer === "downloads");
  elVpnBtn.classList.toggle("active", state.drawer === "vpn");

  renderDrawer();
  requestAnimationFrame(() => {
    void api.setViewportLayout({
      topInset: 84,
      rightInset: state.drawer ? 380 : 0,
    });
  });
}

// ---------------------------------------------------------------------------
// Render Chrome Tabs, Omnibox, Shield, Speed Pill
// ---------------------------------------------------------------------------

function renderTabs() {
  elTabsList.innerHTML = state.tabs
    .map((t) => {
      const iconHtml = t.loading ? ICONS.spinner : t.sleeping ? ICONS.moon : ICONS.globe;
      const tip = t.sleeping
        ? `${t.title} (Mode Tidur: Hemat RAM)`
        : `${t.title} (Klik kanan untuk Mode Tidur RAM)`;
      return `<div class="tab-item ${t.active ? "active" : ""} ${t.sleeping ? "sleeping" : ""}" data-tab-id="${esc(t.id)}" role="tab" tabindex="${t.active ? "0" : "-1"}" aria-selected="${t.active}" title="${esc(tip)}"><span class="tab-dot ${t.loading ? "loading" : ""}">${iconHtml}</span><span class="tab-title">${esc(t.title)}</span><button class="tab-close" data-close-tab="${esc(t.id)}" type="button" aria-label="Tutup tab ${esc(t.title)}">${ICONS.close}</button></div>`;
    })
    .join("");

  const tabNodes = Array.from(elTabsList.querySelectorAll<HTMLElement>("[data-tab-id]"));
  tabNodes.forEach((node, idx) => {
    node.addEventListener("click", (e) => {
      const target = e.target as HTMLElement;
      if (target.closest("[data-close-tab]")) return;
      api.activateTab(node.dataset.tabId!);
    });

    node.addEventListener("keydown", (e) => {
      if ((e.target as HTMLElement).closest("[data-close-tab]")) return;
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        api.activateTab(node.dataset.tabId!);
      } else if (e.key === "Delete") {
        e.preventDefault();
        api.closeTab(node.dataset.tabId!);
      } else if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
        e.preventDefault();
        const nextIdx =
          e.key === "ArrowRight"
            ? (idx + 1) % tabNodes.length
            : (idx - 1 + tabNodes.length) % tabNodes.length;
        const nextNode = tabNodes[nextIdx];
        if (nextNode) {
          nextNode.focus();
          api.activateTab(nextNode.dataset.tabId!);
        }
      }
    });

    node.addEventListener("contextmenu", async (e) => {
      e.preventDefault();
      const id = node.dataset.tabId!;
      try {
        await api.sleepTab(id);
        showToast("Tab ditidurkan untuk menghemat RAM");
      } catch (err) {
        showToast(String(err));
      }
    });
  });

  elTabsList.querySelectorAll<HTMLElement>("[data-close-tab]").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      api.closeTab(btn.dataset.closeTab!);
    });
  });

  const cur = activeTab();
  if (cur && document.activeElement !== elOmniboxInput) {
    elOmniboxInput.value = cur.url === "mash://newtab" ? "" : cur.url;
  }

  renderShield();
  renderInternalStage();
}

function renderShield() {
  const cur = activeTab();
  const count = cur ? cur.blockedCount : 0;
  const paused = !state.adblock.enabled || state.adblock.activeWhitelisted;
  elShieldBtn.classList.toggle("paused", paused);
  elShieldIcon.innerHTML = paused ? ICONS.shieldOff : ICONS.shield;
  elShieldCount.textContent = String(count);
}

function renderDownloadsIndicator() {
  const { totalSpeedBps, activeCount } = state.downloads;
  if (activeCount > 0) {
    elDownloadsBtn.classList.add("downloading");
    elDownloadsSpeed.textContent = totalSpeedBps > 0 ? fmtSpeed(totalSpeedBps) : `${activeCount} aktif`;
  } else if (state.pendingPrompt) {
    elDownloadsBtn.classList.add("downloading");
    elDownloadsSpeed.textContent = "Konfirmasi (1)";
  } else if (state.detectedMedia.length > 0) {
    elDownloadsBtn.classList.remove("downloading");
    elDownloadsSpeed.textContent = `Media (${state.detectedMedia.length})`;
  } else {
    elDownloadsBtn.classList.remove("downloading");
    elDownloadsSpeed.textContent = "Downloads";
  }

  if (activeTab()?.url === "mash://downloads") {
    const listHost = document.getElementById("downloads-page-list");
    if (listHost) {
      listHost.innerHTML = renderDownloadCards(state.downloads.items);
      bindDownloadCardActions(listHost);
    }
  }
  if (state.drawer === "downloads") {
    const listHost = document.getElementById("drawer-dl-list");
    if (listHost) {
      listHost.innerHTML = renderDownloadCards(state.downloads.items);
      bindDownloadCardActions(listHost);
    }
  }
}

function renderSettingsIndicator() {
  elSettingsBtn.classList.toggle("bridge-live", Boolean(state.settings?.agentBridgeEnabled));
  const vpnOn =
    state.settings?.vpnMode === "proxy" ||
    (state.settings?.vpnMode === "wireguard" && Boolean(state.settings?.activeWgTunnel));
  elVpnBtn.classList.toggle("vpn-active", Boolean(vpnOn));
}

// ---------------------------------------------------------------------------
// Internal Stage Router (mash://newtab | downloads | extensions | settings)
// ---------------------------------------------------------------------------

function renderInternalStage() {
  const cur = activeTab();
  if (!cur || !cur.isInternal) {
    elStage.classList.add("external-backing");
    elStage.innerHTML = "";
    return;
  }

  elStage.classList.remove("external-backing");
  if (cur.url === "mash://downloads") {
    renderDownloadsPage();
  } else if (cur.url === "mash://extensions") {
    renderExtensionsPage();
  } else if (cur.url === "mash://settings") {
    renderSettingsPage();
  } else {
    renderNewTabPage();
  }
}

function formatActiveAiLabel(s: AppSettings | null): string {
  if (!s) return "Copilot";
  if (s.aiProvider === "ollama") return `Ollama · ${s.ollamaModel}`;
  if (s.aiProvider === "openai") return `API · ${s.openaiModel}`;
  return `Gemini · ${s.geminiModel}`;
}

function buildModelOptionsHtml(models: string[], current: string, fallbacks: string[]): string {
  const set = new Set<string>();
  if (current.trim()) set.add(current.trim());
  for (const m of models) if (m.trim()) set.add(m.trim());
  if (set.size <= 1) {
    for (const f of fallbacks) set.add(f);
  }
  return Array.from(set)
    .map((m) => `<option value="${esc(m)}" ${m === current ? "selected" : ""}>${esc(m)}</option>`)
    .join("");
}

function renderNewTabPage() {
  const totalBlocked = state.adblock.totalBlocked;
  const dlCount = state.downloads.items.length;
  const extCount = state.extensions.filter((e) => e.enabled).length;
  const aiLabel = formatActiveAiLabel(state.settings);

  elStage.innerHTML = `
    <div class="newtab-wrap">
      <div class="newtab-brand">
        <img
          src="${mashBrowsLogo}"
          alt="Logo Mash Brows"
          width="56"
          height="56"
          fetchpriority="high"
          decoding="async"
          class="newtab-logo"
        />
        <div>
          <h1 class="newtab-heading">Mash Brows</h1>
          <p class="newtab-tagline">Peramban desktop cepat dengan pengunduh multi-segmen, BitTorrent, pemblokir iklan jaringan, dan Copilot halaman aktif.</p>
        </div>
      </div>

      <form class="newtab-search" id="newtab-search-form">
        <span class="tool-icon" style="color:var(--fg-muted)">${ICONS.search}</span>
        <label for="newtab-search-input" class="sr-only">Cari di web, buka URL, atau tempel tautan magnet</label>
        <input id="newtab-search-input" type="text" placeholder="Cari di web, buka URL, atau tempel link magnet:?..." autofocus />
        <button class="btn btn-primary" type="submit">Buka</button>
      </form>

      <div class="workbench-primary">
        <button class="feature-action-tile" data-jump-url="mash://downloads" type="button">
          <div>
            <div class="feature-tile-title">${ICONS.download}<span>Turbo Downloads &amp; Torrent</span></div>
            <div class="feature-tile-desc">Unduhan multi-segmen HTTP dan magnet dalam satu antrean.</div>
          </div>
          <span class="feature-tile-stat tabular">${dlCount} item</span>
        </button>

        <button class="feature-action-tile" data-jump-url="mash://extensions" type="button">
          <div>
            <div class="feature-tile-title">${ICONS.puzzle}<span>Ekstensi Chrome</span></div>
            <div class="feature-tile-desc">Kelola ekstensi unpacked, .crx, dan sinkronisasi profil.</div>
          </div>
          <span class="feature-tile-stat tabular">${extCount} aktif</span>
        </button>
      </div>

      <div class="quick-links-grid">
        ${QUICK_SITES.map(
          (s) => `
            <button class="shortcut-tile" data-jump-url="${esc(s.url)}" type="button">
              <span class="shortcut-name">${esc(s.name)}</span>
              <span class="shortcut-host">${esc(s.host)}</span>
            </button>
          `
        ).join("")}
      </div>

      <div class="status-line">
        <span class="tabular">AdBlocker memblokir <strong>${totalBlocked}</strong> pelacak sesi ini</span>
        <span class="tabular">${esc(aiLabel)}</span>
      </div>
    </div>
  `;

  const form = document.getElementById("newtab-search-form") as HTMLFormElement;
  const input = document.getElementById("newtab-search-input") as HTMLInputElement;
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    if (input.value.trim()) api.navigateTab(input.value.trim());
  });

  elStage.querySelectorAll<HTMLElement>("[data-jump-url]").forEach((btn) => {
    btn.addEventListener("click", () => {
      api.navigateTab(btn.dataset.jumpUrl!);
    });
  });
}

// ---------------------------------------------------------------------------
// Downloads Page & Shared Download Cards (IDM Multi-Segment + BitTorrent)
// ---------------------------------------------------------------------------

function renderDownloadsPage() {
  const maxSeg = state.settings?.maxHttpSegments ?? 8;
  elStage.innerHTML = `
    <div class="page-wrap">
      <div class="page-header">
        <div>
          <h1 class="page-title">Turbo Downloads &amp; BitTorrent</h1>
          <p class="page-subtitle">Unduhan HTTP multi-segmen dinamis (hingga ${maxSeg} koneksi) dan mesin BitTorrent/Magnet menyatu dalam satu antrean.</p>
        </div>
        <button class="btn" id="btn-open-dl-folder" type="button">${ICONS.folder}<span>Buka Folder</span></button>
      </div>

      <form class="input-row" id="dl-add-form">
        <label for="dl-url-input" class="sr-only">Alamat file unduhan, magnet, atau path torrent</label>
        <input class="field-input" id="dl-url-input" type="text" placeholder="Tempel URL HTTP/HTTPS, link magnet:?xt=..., atau path file .torrent..." />
        <button class="btn btn-primary" type="submit">${ICONS.download}<span>Unduh Sekarang</span></button>
      </form>

      <div class="dl-list" id="downloads-page-list">
        ${renderDownloadCards(state.downloads.items)}
      </div>
    </div>
  `;

  document.getElementById("btn-open-dl-folder")!.addEventListener("click", () => {
    if (state.settings?.downloadDir) api.revealInExplorer(state.settings.downloadDir);
  });

  const form = document.getElementById("dl-add-form") as HTMLFormElement;
  const input = document.getElementById("dl-url-input") as HTMLInputElement;
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const url = input.value.trim();
    if (!url) return;
    try {
      await api.startDownload(url);
      input.value = "";
      showToast("Unduhan dimulai di Turbo Engine");
    } catch (err) {
      showToast(`Gagal: ${String(err)}`);
    }
  });

  bindDownloadCardActions(document.getElementById("downloads-page-list")!);
}

function renderDownloadCards(items: DownloadItem[]): string {
  if (items.length === 0) {
    return `<div class="empty-state">Belum ada antrean unduhan. Klik tautan file di situs web atau tempel URL / magnet:? di kolom atas untuk memulai.</div>`;
  }

  return items
    .map((d) => {
      const pct =
        d.totalBytes > 0
          ? Math.min(100, (d.downloadedBytes / d.totalBytes) * 100)
          : d.state === "completed"
          ? 100
          : 0;
      const isDone = d.state === "completed";
      const isActive = d.state === "downloading" || d.state === "queued";
      const kindBadge =
        d.kind === "torrent"
          ? `<span class="status-tag status-torrent">BitTorrent</span>`
          : `<span class="status-tag status-http">HTTP Turbo</span>`;
      const stateBadge =
        d.state === "completed"
          ? `<span class="status-tag status-done">Selesai</span>`
          : d.state === "error"
          ? `<span class="status-tag status-err">Gagal</span>`
          : "";

      const extraMeta =
        d.kind === "torrent"
          ? `<span>${d.peers} peers</span><span>Unggah ${fmtSpeed(d.uploadSpeedBps)}</span>`
          : `<span>${d.segments.length || 1} segmen · ${d.activeWorkers} koneksi</span>`;

      const segHtml =
        d.kind === "http" && d.segments.length > 1
          ? `<div class="segments-grid" title="Progres segmen paralel dinamis">
              ${d.segments
                .map((s) => {
                  const len = Math.max(1, s.end - s.start);
                  const spct = Math.min(100, ((s.current - s.start) / len) * 100);
                  return `<div class="seg-cell"><div class="seg-fill ${s.done ? "done" : ""}" style="width:${spct.toFixed(1)}%"></div></div>`;
                })
                .join("")}
            </div>`
          : "";

      return `
        <article class="dl-card">
          <div class="dl-top">
            <div style="min-width:0;flex:1">
              <div class="dl-name">${esc(d.name)}</div>
              <div class="dl-meta tabular" style="margin-top:4px">
                ${kindBadge}
                ${stateBadge}
                <span>${fmtBytes(d.downloadedBytes)} / ${d.totalBytes > 0 ? fmtBytes(d.totalBytes) : "?"} (${pct.toFixed(1)}%)</span>
                ${isActive ? `<strong style="color:var(--accent)">${fmtSpeed(d.speedBps)}</strong>` : ""}
                ${extraMeta}
              </div>
              ${d.error ? `<div style="color:var(--danger);font-size:var(--text-sm);margin-top:4px">${esc(d.error)}</div>` : ""}
            </div>
            <div class="dl-actions">
              ${
                isActive
                  ? `<button class="btn btn-sm" data-dl-pause="${esc(d.id)}" type="button">${ICONS.pause}<span>Jeda</span></button>`
                  : !isDone
                  ? `<button class="btn btn-sm btn-primary" data-dl-resume="${esc(d.id)}" type="button">${ICONS.play}<span>Lanjut</span></button>`
                  : ""
              }
              <button class="btn btn-sm" data-dl-reveal="${esc(d.savePath)}" type="button" title="Tampilkan di Explorer" aria-label="Tampilkan ${esc(d.name)} di Explorer">${ICONS.folder}</button>
              <button class="btn btn-sm btn-danger" data-dl-remove="${esc(d.id)}" type="button" title="Hapus dari daftar" aria-label="Hapus ${esc(d.name)} dari daftar">${ICONS.trash}</button>
            </div>
          </div>

          <div class="progress-track">
            <div class="progress-fill ${isDone ? "done" : ""}" style="width:${pct.toFixed(1)}%"></div>
          </div>
          ${segHtml}
        </article>
      `;
    })
    .join("");
}

function bindDownloadCardActions(container: HTMLElement) {
  container.querySelectorAll<HTMLElement>("[data-dl-pause]").forEach((btn) => {
    btn.addEventListener("click", () => api.pauseDownload(btn.dataset.dlPause!));
  });
  container.querySelectorAll<HTMLElement>("[data-dl-resume]").forEach((btn) => {
    btn.addEventListener("click", () => api.resumeDownload(btn.dataset.dlResume!));
  });
  container.querySelectorAll<HTMLElement>("[data-dl-reveal]").forEach((btn) => {
    btn.addEventListener("click", () => api.revealInExplorer(btn.dataset.dlReveal!));
  });
  container.querySelectorAll<HTMLElement>("[data-dl-remove]").forEach((btn) => {
    btn.addEventListener("click", () => api.removeDownload(btn.dataset.dlRemove!, false));
  });
}

// ---------------------------------------------------------------------------
// Chrome Extensions Page (.crx / .zip / Unpacked Folder / Chrome Profile)
// ---------------------------------------------------------------------------

function renderExtensionsPage() {
  const defaultProfile =
    state.chromeProfiles.find((p) => p.profileDir === "Profile 10")?.profileDir ||
    state.chromeProfiles[0]?.profileDir ||
    "Profile 10";

  const chromeImportCard = `
    <section class="settings-group" style="margin-bottom:18px">
      <div style="display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap">
        <div>
          <h2>Impor Ekstensi dari Google Chrome</h2>
          <p class="setting-hint" style="margin:4px 0 0">Salin dan aktifkan seluruh ekstensi dari profil Google Chrome lokal Anda ke Mash Brows.</p>
        </div>
        <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
          <label for="chrome-profile-select" class="sr-only">Pilih profil Google Chrome</label>
          <select class="field-select" id="chrome-profile-select" style="min-width:220px;max-width:290px">
            ${
              state.chromeProfiles.length > 0
                ? state.chromeProfiles
                    .map(
                      (p) =>
                        `<option value="${esc(p.profileDir)}" ${p.profileDir === defaultProfile ? "selected" : ""}>${esc(p.displayName)} (${esc(p.profileDir)} · ${p.extensionCount} ext)</option>`
                    )
                    .join("")
                : `<option value="Profile 10">Profile 10</option>`
            }
          </select>
          <button class="btn btn-primary" id="btn-import-chrome" type="button" ${state.extImportBusy ? "disabled" : ""}>
            ${ICONS.download}<span>${state.extImportBusy ? "Mengimpor..." : "Impor Semua"}</span>
          </button>
        </div>
      </div>
    </section>
  `;

  elStage.innerHTML = `
    <div class="page-wrap">
      <div class="page-header">
        <div>
          <h1 class="page-title">Ekstensi Chrome &amp; Edge (${state.extensions.length})</h1>
          <p class="page-subtitle">Muat ekstensi Chromium dari folder unpacked, file .crx/.zip, atau impor langsung dari profil Google Chrome.</p>
        </div>
      </div>

      ${chromeImportCard}

      <form class="input-row" id="ext-install-form" style="flex-wrap:wrap;margin-bottom:14px">
        <label for="ext-path-input" class="sr-only">Path folder ekstensi unpacked atau file .crx dan .zip</label>
        <input class="field-input" id="ext-path-input" type="text" placeholder="Pilih folder ekstensi unpacked atau file .crx / .zip..." style="min-width:260px" />
        <button class="btn" id="btn-browse-ext-dir" type="button" title="Cari folder ekstensi unpacked">${ICONS.folder}<span>Pilih Folder</span></button>
        <button class="btn" id="btn-browse-ext-file" type="button" title="Cari file .crx atau .zip">${ICONS.search}<span>Cari .crx/.zip</span></button>
        <button class="btn btn-primary" type="submit">${ICONS.puzzle}<span>Pasang</span></button>
      </form>

      ${
        state.extensions.length > 0
          ? `<div class="ext-toolbar">
              <span class="tabular" style="font-size:var(--text-sm);color:var(--fg-secondary)"><strong>${state.extensions.filter((e) => e.enabled).length}</strong> aktif dari ${state.extensions.length} ekstensi terpasang</span>
              <div style="width:min(280px,100%)">
                <label for="ext-filter-input" class="sr-only">Filter nama ekstensi</label>
                <input class="field-input" id="ext-filter-input" type="text" placeholder="Filter ekstensi terpasang..." style="height:32px;font-size:var(--text-sm)" />
              </div>
            </div>`
          : ""
      }

      <div id="ext-list">
        ${
          state.extensions.length === 0
            ? `<div class="empty-state">Belum ada ekstensi tambahan terpasang. Pilih profil Chrome di atas lalu klik Impor Semua, atau pilih folder/.crx secara langsung.</div>`
            : `<div class="ext-ledger">${state.extensions
                .map(
                  (ext) => `
                  <article class="ext-row ${ext.enabled ? "" : "is-disabled"}" data-ext-search="${esc(`${ext.name} ${ext.description}`.toLowerCase())}">
                    <div class="ext-main">
                      <div class="ext-icon-box">
                        ${
                          ext.iconDataUrl
                            ? `<img src="${ext.iconDataUrl}" alt="" width="24" height="24" class="ext-icon-img" />`
                            : ICONS.puzzle
                        }
                      </div>
                      <div class="ext-copy">
                        <div class="ext-title-line">
                          <span class="dl-name">${esc(ext.name)}</span>
                          <span class="tabular" style="color:var(--fg-muted);font-size:var(--text-sm)">v${esc(ext.version)}</span>
                        </div>
                        <div class="ext-desc" title="${esc(ext.description)}">${esc(ext.description)}</div>
                      </div>
                    </div>
                    <div class="dl-actions">
                      ${
                        ext.popupPath
                          ? `<button class="btn btn-sm" data-ext-popup="${esc(ext.id)}" type="button">${ICONS.external}<span>Popup</span></button>`
                          : ""
                      }
                      <button class="btn btn-sm" data-ext-folder="${esc(ext.path)}" type="button" title="Buka folder ekstensi: ${esc(ext.path)}" aria-label="Buka folder ekstensi ${esc(ext.name)}">${ICONS.folder}</button>
                      <input class="toggle-switch" type="checkbox" data-ext-toggle="${esc(ext.id)}" ${ext.enabled ? "checked" : ""} aria-label="Aktifkan ekstensi ${esc(ext.name)}" />
                      <button class="btn btn-sm btn-danger" data-ext-remove="${esc(ext.id)}" type="button" title="Hapus ekstensi" aria-label="Hapus ekstensi ${esc(ext.name)}">${ICONS.trash}</button>
                    </div>
                  </article>
                `
                )
                .join("")}</div>`
        }
      </div>
    </div>
  `;

  const form = document.getElementById("ext-install-form") as HTMLFormElement;
  const input = document.getElementById("ext-path-input") as HTMLInputElement;

  const installPath = async (path: string) => {
    const clean = path.trim();
    if (!clean) return;
    try {
      const ext = await api.installExtension(clean);
      input.value = "";
      state.extensions = await api.listExtensions();
      renderExtensionsPage();
      showToast(`Ekstensi "${ext.name}" berhasil dipasang`);
    } catch (err) {
      showToast(`Gagal pasang ekstensi: ${String(err)}`);
    }
  };

  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    await installPath(input.value);
  });

  document.getElementById("btn-browse-ext-dir")!.addEventListener("click", async () => {
    const picked = await api.pickFolder("Pilih Folder Ekstensi Chrome (Unpacked)", input.value.trim() || undefined);
    if (picked) {
      input.value = picked;
      await installPath(picked);
    }
  });

  document.getElementById("btn-browse-ext-file")!.addEventListener("click", async () => {
    const picked = await api.pickFile({
      title: "Pilih File Ekstensi (.crx / .zip)",
      filterName: "Chrome Extension",
      extensions: ["crx", "zip"],
    });
    if (picked) {
      input.value = picked;
      await installPath(picked);
    }
  });

  document.getElementById("btn-import-chrome")!.addEventListener("click", async () => {
    const profSel = document.getElementById("chrome-profile-select") as HTMLSelectElement;
    const profileDir = profSel.value;
    state.extImportBusy = true;
    renderExtensionsPage();
    try {
      const rep = await api.importChromeProfileExtensions(profileDir);
      state.extensions = await api.listExtensions();
      const errNote = rep.errors.length > 0 ? ` (${rep.errors.length} dilewati)` : "";
      showToast(`Berhasil impor ${rep.imported.length} ekstensi dari ${rep.profileDir}${errNote}`);
    } catch (err) {
      showToast(String(err));
    } finally {
      state.extImportBusy = false;
      renderExtensionsPage();
    }
  });

  document.getElementById("ext-filter-input")?.addEventListener("input", (e) => {
    const q = (e.target as HTMLInputElement).value.trim().toLowerCase();
    elStage.querySelectorAll<HTMLElement>("[data-ext-search]").forEach((row) => {
      const match = !q || (row.dataset.extSearch ?? "").includes(q);
      row.style.display = match ? "flex" : "none";
    });
  });

  elStage.querySelectorAll<HTMLInputElement>("[data-ext-toggle]").forEach((cb) => {
    cb.addEventListener("change", async () => {
      await api.toggleExtension(cb.dataset.extToggle!, cb.checked);
      state.extensions = await api.listExtensions();
      cb.closest(".ext-row")?.classList.toggle("is-disabled", !cb.checked);
    });
  });

  elStage.querySelectorAll<HTMLElement>("[data-ext-folder]").forEach((btn) => {
    btn.addEventListener("click", () => {
      api.revealInExplorer(btn.dataset.extFolder!);
    });
  });

  elStage.querySelectorAll<HTMLElement>("[data-ext-popup]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        await api.openExtensionPopup(btn.dataset.extPopup!);
      } catch (err) {
        showToast(String(err));
      }
    });
  });

  elStage.querySelectorAll<HTMLElement>("[data-ext-remove]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await api.removeExtension(btn.dataset.extRemove!);
      state.extensions = await api.listExtensions();
      renderExtensionsPage();
      showToast("Ekstensi dihapus");
    });
  });
}

// ---------------------------------------------------------------------------
// Settings Page (General, Downloader, AdBlock, AI Provider Selector, MCP Bridge)
// ---------------------------------------------------------------------------

function renderSettingsPage() {
  const s = state.settings;
  if (!s) return;

  const mcpSnippet = JSON.stringify(
    {
      mcpServers: {
        mashbrows: {
          command: "node",
          args: ["d:/Game Mash_/Antigravity Project/Proyek Sederhana/Mash Brows/mcp-server/mashbrow-mcp.mjs"],
        },
      },
    },
    null,
    2
  );

  elStage.innerHTML = `
    <div class="page-wrap">
      <div class="page-header">
        <div>
          <h1 class="page-title">Pengaturan Mash Brows</h1>
          <p class="page-subtitle">Atur tampilan, mesin Turbo Downloader, model Copilot (Gemini / OpenAI / Ollama), serta jembatan agen lokal.</p>
        </div>
        <button class="btn btn-primary" id="btn-save-settings" type="button">Simpan Perubahan</button>
      </div>

      <!-- 1. Appearance & Browser -->
      <section class="settings-group">
        <h2>Tampilan &amp; Navigasi</h2>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-theme">Tema Antarmuka</label>
            <span class="setting-hint">Mode gelap atau terang ber-kontras tinggi (WCAG AA).</span>
          </div>
          <select class="field-select" id="set-theme" style="max-width:190px">
            <option value="dark" ${s.theme === "dark" ? "selected" : ""}>Dark</option>
            <option value="light" ${s.theme === "light" ? "selected" : ""}>Light</option>
          </select>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-search">Mesin Pencari Omnibox</label>
            <span class="setting-hint">Dipakai saat mengetik kata kunci di bilah alamat.</span>
          </div>
          <select class="field-select" id="set-search" style="max-width:190px">
            <option value="google" ${s.searchEngine === "google" ? "selected" : ""}>Google</option>
            <option value="duckduckgo" ${s.searchEngine === "duckduckgo" ? "selected" : ""}>DuckDuckGo</option>
            <option value="bing" ${s.searchEngine === "bing" ? "selected" : ""}>Bing</option>
          </select>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-adblock">AdBlocker Bawaan</label>
            <span class="setting-hint">Blokir iklan &amp; pelacak langsung di level jaringan WebView2.</span>
          </div>
          <input class="toggle-switch" id="set-adblock" type="checkbox" ${s.adblockEnabled ? "checked" : ""} />
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-mem-saver">Mode Hemat RAM &amp; Tidur Tab Otomatis</label>
            <span class="setting-hint">Aktifkan target memori rendah WebView2 &amp; bekukan otomatis tab latar belakang (0% CPU).</span>
          </div>
          <div style="display:flex;align-items:center;gap:8px">
            <button class="btn btn-sm" id="btn-sleep-all" type="button">${ICONS.moon}<span>Tidurkan Tab Latar</span></button>
            <input class="toggle-switch" id="set-mem-saver" type="checkbox" ${s.memorySaverEnabled ? "checked" : ""} />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-sleep-mins">Jeda Tidur Otomatis: <strong id="sleep-val" class="tabular">${s.tabSleepMinutes}</strong> menit</label>
            <span class="setting-hint">Tab non-aktif yang menganggur akan masuk mode tidur (klik kanan tab untuk tidur instan).</span>
          </div>
          <input id="set-sleep-mins" type="range" min="1" max="30" value="${s.tabSleepMinutes}" style="width:190px;accent-color:var(--accent-solid)" />
        </div>
      </section>

      <!-- 2. Turbo Downloader -->
      <section class="settings-group">
        <h2>Turbo Downloader &amp; BitTorrent</h2>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-dl-dir">Folder Simpan Unduhan</label>
            <span class="setting-hint">Lokasi penyimpanan file HTTP multi-segmen dan hasil BitTorrent.</span>
          </div>
          <div class="control-pair">
            <input class="field-input" id="set-dl-dir" type="text" value="${esc(s.downloadDir)}" />
            <button class="btn btn-sm" id="btn-browse-dl-dir" type="button" title="Pilih folder dari Explorer">${ICONS.folder}<span>Pilih Folder</span></button>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-segments">Jumlah Segmen HTTP Paralel: <strong id="seg-val" class="tabular">${s.maxHttpSegments}</strong></label>
            <span class="setting-hint">Jumlah koneksi simultan per file (1 sampai 16 segmen dinamis).</span>
          </div>
          <input id="set-segments" type="range" min="1" max="16" value="${s.maxHttpSegments}" style="width:190px;accent-color:var(--accent-solid)" />
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-intercept">Tangkap Unduhan Browser Otomatis</label>
            <span class="setting-hint">Alihkan klik unduhan &amp; magnet dari web langsung ke mesin unduh Mash Brows.</span>
          </div>
          <input class="toggle-switch" id="set-intercept" type="checkbox" ${s.interceptDownloads ? "checked" : ""} />
        </div>
      </section>

      <!-- 3. Copilot Side Panel -->
      <section class="settings-group">
        <div style="display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap">
          <h2>Panel Copilot (Opsi Model &amp; Cek Koneksi)</h2>
          <button class="btn btn-sm btn-primary" id="btn-test-ai" type="button" ${state.aiCheckBusy ? "disabled" : ""}>${state.aiCheckBusy ? "Mengecek..." : "Tes Koneksi & Muat Model"}</button>
        </div>

        ${
          state.aiCheckResult
            ? `<div class="ai-check-banner ${state.aiCheckResult.ok ? "ok" : "err"}">
                <span><strong>${state.aiCheckResult.ok ? "OK" : "Gagal"}:</strong> ${esc(state.aiCheckResult.statusText)}</span>
                <span class="tabular mono">${state.aiCheckResult.latencyMs} ms</span>
              </div>`
            : ""
        }

        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-ai-provider">Provider AI Aktif</label>
            <span class="setting-hint">Pilih antara Gemini API, OpenAI-Compatible (sk-...), atau Ollama Lokal (offline).</span>
          </div>
          <select class="field-select" id="set-ai-provider" style="max-width:240px">
            <option value="gemini" ${s.aiProvider === "gemini" ? "selected" : ""}>Gemini API (Google)</option>
            <option value="openai" ${s.aiProvider === "openai" ? "selected" : ""}>OpenAI-Compatible (sk-...)</option>
            <option value="ollama" ${s.aiProvider === "ollama" ? "selected" : ""}>Ollama Lokal (Offline)</option>
          </select>
        </div>

        <div id="provider-gemini-box" style="display:${s.aiProvider === "gemini" ? "flex" : "none"};flex-direction:column;gap:12px">
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-gemini-key">Gemini API Key</label>
              <span class="setting-hint">Mendukung kunci AIza... maupun AQ...; tersimpan lokal di perangkat Anda.</span>
            </div>
            <div class="control-pair">
              <input class="field-input" id="set-gemini-key" type="password" value="${esc(s.geminiApiKey)}" placeholder="AIza... atau AQ...." />
              <button class="btn btn-sm" id="btn-detect-gemini" type="button">Muat Model</button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-gemini-model">Pilih Model Gemini</label>
              <span class="setting-hint">Terisi otomatis saat klik Muat Model atau Tes Koneksi.</span>
            </div>
            <select class="field-select" id="set-gemini-model" style="max-width:300px">
              ${buildModelOptionsHtml(state.geminiModels, s.geminiModel, [
                "gemini-2.5-flash",
                "gemini-2.5-pro",
                "gemini-4-hydrogen",
                "gemini-4-carbon",
              ])}
            </select>
          </div>
        </div>

        <div id="provider-openai-box" style="display:${s.aiProvider === "openai" ? "flex" : "none"};flex-direction:column;gap:12px">
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-openai-preset">Preset Layanan</label>
              <span class="setting-hint">Isi cepat Base URL populer, atau ketik alamat gateway Anda sendiri.</span>
            </div>
            <select class="field-select" id="set-openai-preset" style="max-width:240px">
              <option value="">Pilih Preset Cepat</option>
              <option value="https://api.openai.com/v1|gpt-4o-mini">OpenAI Official</option>
              <option value="https://api.deepseek.com/v1|deepseek-chat">DeepSeek</option>
              <option value="https://openrouter.ai/api/v1|openai/gpt-4o-mini">OpenRouter</option>
              <option value="https://dashscope-intl.aliyuncs.com/compatible-mode/v1|qwen-plus">Alibaba DashScope (Qwen)</option>
              <option value="https://api.groq.com/openai/v1|llama-3.3-70b-versatile">Groq</option>
              <option value="http://127.0.0.1:1234/v1|local-model">LM Studio / Local Proxy</option>
            </select>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-openai-url">Base URL API</label>
              <span class="setting-hint">Harus berakhir di /v1 (otomatis dipanggil ke /chat/completions atau /responses).</span>
            </div>
            <input class="field-input" id="set-openai-url" type="text" value="${esc(s.openaiBaseUrl)}" placeholder="https://api.openai.com/v1" style="max-width:340px" />
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-openai-key">API Key (sk-...)</label>
              <span class="setting-hint">Tempel kunci Anda di sini; disimpan lokal saja.</span>
            </div>
            <div class="control-pair">
              <input class="field-input" id="set-openai-key" type="password" value="${esc(s.openaiApiKey)}" placeholder="sk-..." />
              <button class="btn btn-sm" id="btn-detect-openai" type="button">Muat Model</button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-openai-mode">Protokol Endpoint API</label>
              <span class="setting-hint">Auto otomatis beralih ke /v1/responses jika gateway menonaktifkan /v1/chat/completions.</span>
            </div>
            <select class="field-select" id="set-openai-mode" style="max-width:260px">
              <option value="auto" ${s.openaiApiMode === "auto" ? "selected" : ""}>Auto (Deteksi Otomatis)</option>
              <option value="responses" ${s.openaiApiMode === "responses" ? "selected" : ""}>Responses API (/v1/responses)</option>
              <option value="chat_completions" ${s.openaiApiMode === "chat_completions" ? "selected" : ""}>Chat Completions (/v1/chat/completions)</option>
            </select>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-openai-model">Pilih Model API</label>
              <span class="setting-hint">Klik Muat Model untuk mengisi daftar dropdown otomatis.</span>
            </div>
            <select class="field-select" id="set-openai-model" style="max-width:300px">
              ${buildModelOptionsHtml(state.openaiModels, s.openaiModel, ["gpt-4o-mini", "deepseek-chat"])}
            </select>
          </div>
        </div>

        <div id="provider-ollama-box" style="display:${s.aiProvider === "ollama" ? "flex" : "none"};flex-direction:column;gap:12px">
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-ollama-url">Endpoint Ollama Lokal</label>
              <span class="setting-hint">Default http://127.0.0.1:11434</span>
            </div>
            <div class="control-pair">
              <input class="field-input" id="set-ollama-url" type="text" value="${esc(s.ollamaUrl)}" />
              <button class="btn btn-sm" id="btn-detect-ollama" type="button">Muat Model</button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <label class="setting-label" for="set-ollama-model">Pilih Model Ollama</label>
              <span class="setting-hint">Model yang terpasang di Ollama lokal Anda.</span>
            </div>
            <select class="field-select" id="set-ollama-model" style="max-width:300px">
              ${buildModelOptionsHtml(state.ollamaModels, s.ollamaModel, ["llama3.2", "qwen2.5:7b"])}
            </select>
          </div>
        </div>
      </section>

      <!-- 4. Agent Control & Antigravity MCP Bridge -->
      <section class="settings-group">
        <h2>Jembatan Agen Lokal &amp; Antigravity MCP</h2>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-bridge-enabled">Aktifkan Local Agent Bridge (127.0.0.1:${s.agentBridgePort})</label>
            <span class="setting-hint">Default mati. Nyalakan hanya saat Anda ingin Antigravity mengendalikan tab &amp; unduhan Mash Brows.</span>
          </div>
          <input class="toggle-switch" id="set-bridge-enabled" type="checkbox" ${s.agentBridgeEnabled ? "checked" : ""} />
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <label class="setting-label" for="set-cdp-enabled">Aktifkan Remote CDP Port (${s.cdpPort})</label>
            <span class="setting-hint">Memungkinkan Playwright / DevTools MCP terhubung ke WebView2 Mash Brows (berlaku setelah aplikasi dibuka ulang).</span>
          </div>
          <input class="toggle-switch" id="set-cdp-enabled" type="checkbox" ${s.cdpEnabled ? "checked" : ""} />
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">Konfigurasi MCP untuk Antigravity</span>
            <span class="setting-hint">Token lokal tersimpan otomatis dan dibaca langsung oleh skrip mashbrow-mcp.mjs.</span>
          </div>
          <button class="btn btn-sm" id="btn-copy-mcp" type="button">Salin JSON MCP</button>
        </div>
        <div class="code-box">${esc(mcpSnippet)}</div>
      </section>
    </div>
  `;

  const providerSel = document.getElementById("set-ai-provider") as HTMLSelectElement;
  const geminiBox = document.getElementById("provider-gemini-box")!;
  const openaiBox = document.getElementById("provider-openai-box")!;
  const ollamaBox = document.getElementById("provider-ollama-box")!;
  const geminiModelSel = document.getElementById("set-gemini-model") as HTMLSelectElement;
  const openaiModelSel = document.getElementById("set-openai-model") as HTMLSelectElement;
  const ollamaModelSel = document.getElementById("set-ollama-model") as HTMLSelectElement;
  const segRange = document.getElementById("set-segments") as HTMLInputElement;
  const segVal = document.getElementById("seg-val")!;
  const sleepRange = document.getElementById("set-sleep-mins") as HTMLInputElement;
  const sleepVal = document.getElementById("sleep-val")!;

  const collectDraftSettings = (): AppSettings => ({
    ...s,
    theme: ((document.getElementById("set-theme") as HTMLSelectElement).value as "dark" | "light") || "dark",
    searchEngine: ((document.getElementById("set-search") as HTMLSelectElement).value as AppSettings["searchEngine"]) || "google",
    adblockEnabled: (document.getElementById("set-adblock") as HTMLInputElement).checked,
    downloadDir: (document.getElementById("set-dl-dir") as HTMLInputElement).value.trim() || s.downloadDir,
    maxHttpSegments: Number(segRange.value) || 8,
    interceptDownloads: (document.getElementById("set-intercept") as HTMLInputElement).checked,
    aiProvider: (providerSel.value as "gemini" | "openai" | "ollama") || "gemini",
    geminiApiKey: (document.getElementById("set-gemini-key") as HTMLInputElement).value.trim(),
    geminiModel: geminiModelSel.value.trim() || "gemini-2.5-flash",
    openaiBaseUrl: (document.getElementById("set-openai-url") as HTMLInputElement).value.trim() || "https://api.openai.com/v1",
    openaiApiKey: (document.getElementById("set-openai-key") as HTMLInputElement).value.trim(),
    openaiModel: openaiModelSel.value.trim() || "gpt-4o-mini",
    openaiApiMode: ((document.getElementById("set-openai-mode") as HTMLSelectElement).value as AppSettings["openaiApiMode"]) || "auto",
    ollamaUrl: (document.getElementById("set-ollama-url") as HTMLInputElement).value.trim() || "http://127.0.0.1:11434",
    ollamaModel: ollamaModelSel.value.trim() || "llama3.2",
    cachedGeminiModels: state.geminiModels,
    cachedOpenaiModels: state.openaiModels,
    cachedOllamaModels: state.ollamaModels,
    memorySaverEnabled: (document.getElementById("set-mem-saver") as HTMLInputElement).checked,
    tabSleepMinutes: Number(sleepRange.value) || 3,
    agentBridgeEnabled: (document.getElementById("set-bridge-enabled") as HTMLInputElement).checked,
    cdpEnabled: (document.getElementById("set-cdp-enabled") as HTMLInputElement).checked,
  });

  providerSel.addEventListener("change", () => {
    geminiBox.style.display = providerSel.value === "gemini" ? "flex" : "none";
    openaiBox.style.display = providerSel.value === "openai" ? "flex" : "none";
    ollamaBox.style.display = providerSel.value === "ollama" ? "flex" : "none";
  });

  const openaiPreset = document.getElementById("set-openai-preset") as HTMLSelectElement;
  openaiPreset.addEventListener("change", () => {
    if (!openaiPreset.value) return;
    const [baseUrl, model] = openaiPreset.value.split("|");
    (document.getElementById("set-openai-url") as HTMLInputElement).value = baseUrl;
    openaiModelSel.innerHTML = buildModelOptionsHtml(state.openaiModels, model, ["gpt-4o-mini", "deepseek-chat"]);
    openaiModelSel.value = model;
  });

  document.getElementById("btn-detect-gemini")!.addEventListener("click", async () => {
    const apiKey = (document.getElementById("set-gemini-key") as HTMLInputElement).value.trim();
    if (!apiKey) {
      showToast("Tempel Gemini API Key terlebih dahulu");
      return;
    }
    try {
      const models = await api.listGeminiModels(apiKey);
      state.geminiModels = models;
      const keep = models.includes(geminiModelSel.value) ? geminiModelSel.value : models[0] || "gemini-2.5-flash";
      geminiModelSel.innerHTML = buildModelOptionsHtml(models, keep, ["gemini-2.5-flash"]);
      geminiModelSel.value = keep;
      showToast(models.length > 0 ? `Ditemukan ${models.length} model chat Gemini` : "Daftar model Gemini kosong");
    } catch (err) {
      showToast(String(err));
    }
  });

  document.getElementById("btn-detect-openai")!.addEventListener("click", async () => {
    const baseUrl = (document.getElementById("set-openai-url") as HTMLInputElement).value.trim();
    const apiKey = (document.getElementById("set-openai-key") as HTMLInputElement).value.trim();
    try {
      const models = await api.listOpenaiModels(baseUrl, apiKey);
      state.openaiModels = models;
      const keep = models.includes(openaiModelSel.value) ? openaiModelSel.value : models[0] || "gpt-4o-mini";
      openaiModelSel.innerHTML = buildModelOptionsHtml(models, keep, ["gpt-4o-mini", "deepseek-chat"]);
      openaiModelSel.value = keep;
      showToast(models.length > 0 ? `Terhubung: ditemukan ${models.length} model` : "Endpoint terhubung, tetapi daftar model kosong");
    } catch (err) {
      showToast(String(err));
    }
  });

  document.getElementById("btn-detect-ollama")!.addEventListener("click", async () => {
    const url = (document.getElementById("set-ollama-url") as HTMLInputElement).value.trim();
    try {
      const models = await api.listOllamaModels(url);
      state.ollamaModels = models;
      const keep = models.includes(ollamaModelSel.value) ? ollamaModelSel.value : models[0] || "llama3.2";
      ollamaModelSel.innerHTML = buildModelOptionsHtml(models, keep, ["llama3.2", "qwen2.5:7b"]);
      ollamaModelSel.value = keep;
      showToast(models.length > 0 ? `Ditemukan ${models.length} model Ollama lokal` : "Ollama terhubung, tetapi belum ada model yang ditarik");
    } catch (err) {
      showToast(String(err));
    }
  });

  document.getElementById("btn-test-ai")!.addEventListener("click", async () => {
    const draft = collectDraftSettings();
    state.aiCheckBusy = true;
    state.aiCheckResult = null;
    state.settings = draft;
    renderSettingsPage();
    try {
      const res = await api.testAiConnection(draft);
      state.aiCheckResult = res;
      if (res.models.length > 0) {
        if (draft.aiProvider === "gemini") {
          state.geminiModels = res.models;
          if (!res.models.includes(draft.geminiModel)) draft.geminiModel = res.models[0];
          draft.cachedGeminiModels = res.models;
        } else if (draft.aiProvider === "openai") {
          state.openaiModels = res.models;
          if (!res.models.includes(draft.openaiModel)) draft.openaiModel = res.models[0];
          draft.cachedOpenaiModels = res.models;
        } else {
          state.ollamaModels = res.models;
          if (!res.models.includes(draft.ollamaModel)) draft.ollamaModel = res.models[0];
          draft.cachedOllamaModels = res.models;
        }
      }
      if (res.ok) {
        state.settings = await api.updateSettings(draft);
        if (state.drawer === "ai") renderDrawer();
      } else {
        state.settings = draft;
      }
      showToast(res.ok ? `Koneksi AI siap (${res.latencyMs} ms)` : `Tes koneksi gagal`);
    } catch (err) {
      state.aiCheckResult = {
        ok: false,
        provider: draft.aiProvider,
        model: "",
        latencyMs: 0,
        statusText: String(err),
        models: [],
      };
      showToast(String(err));
    } finally {
      state.aiCheckBusy = false;
      renderSettingsPage();
    }
  });

  segRange.addEventListener("input", () => {
    segVal.textContent = segRange.value;
  });

  document.getElementById("btn-browse-dl-dir")!.addEventListener("click", async () => {
    const dlInput = document.getElementById("set-dl-dir") as HTMLInputElement;
    const picked = await api.pickFolder("Pilih Folder Simpan Unduhan", dlInput.value.trim() || undefined);
    if (picked) {
      dlInput.value = picked;
    }
  });

  sleepRange.addEventListener("input", () => {
    sleepVal.textContent = sleepRange.value;
  });

  document.getElementById("btn-sleep-all")!.addEventListener("click", async () => {
    const n = await api.sleepInactiveTabs();
    showToast(n > 0 ? `${n} tab latar ditidurkan untuk menghemat RAM` : "Tidak ada tab web latar yang aktif");
  });

  document.getElementById("btn-copy-mcp")!.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(mcpSnippet);
      showToast("Konfigurasi MCP berhasil disalin");
    } catch {
      showToast("Salin manual dari kotak JSON di bawah");
    }
  });

  document.getElementById("btn-save-settings")!.addEventListener("click", async () => {
    const next = collectDraftSettings();
    try {
      state.settings = await api.updateSettings(next);
      applyTheme(state.settings.theme);
      state.adblock = await api.getAdblockStatus();
      renderShield();
      renderSettingsIndicator();
      if (state.drawer === "ai") renderDrawer();
      showToast("Pengaturan Mash Brows tersimpan");
    } catch (err) {
      showToast(`Gagal menyimpan: ${String(err)}`);
    }
  });
}

// ---------------------------------------------------------------------------
// Right Side Drawer (Copilot | Quick Downloads | VPN & Privacy)
// ---------------------------------------------------------------------------

function renderDrawer() {
  if (!state.drawer) {
    elDrawer.innerHTML = "";
    return;
  }

  if (state.drawer === "downloads") {
    const p = state.pendingPrompt;
    const confirmHtml = p
      ? `<form class="idm-confirm-card" id="idm-confirm-form">
          <div class="idm-confirm-head">
            <div style="display:flex;align-items:center;gap:6px">
              <span class="status-tag ${p.kind === "torrent" ? "status-torrent" : "status-http"}">${p.kind === "torrent" ? "BitTorrent" : "HTTP Turbo"}</span>
              ${p.hasCookies ? `<span class="status-tag status-done">Cookie Sesi</span>` : ""}
            </div>
            <span class="tabular" style="font-size:var(--text-sm);color:var(--fg-secondary)">${p.totalBytes > 0 ? fmtBytes(p.totalBytes) : "Ukuran otomatis"}</span>
          </div>
          <div class="idm-field">
            <label for="idm-fname">Nama File</label>
            <input class="field-input" id="idm-fname" type="text" value="${esc(p.filename)}" />
          </div>
          <div class="idm-field">
            <label for="idm-dir">Folder Simpan</label>
            <div style="display:flex;gap:6px">
              <input class="field-input" id="idm-dir" type="text" value="${esc(p.saveDir)}" />
              <button class="btn btn-sm" id="btn-browse-idm-dir" type="button" title="Pilih folder simpan" aria-label="Pilih folder simpan">${ICONS.folder}</button>
            </div>
          </div>
          ${
            p.kind === "http"
              ? `<div class="idm-field">
                  <label for="idm-segs">Segmen Paralel: <strong id="idm-seg-val" class="tabular">${p.maxSegments}</strong> koneksi</label>
                  <input id="idm-segs" type="range" min="1" max="16" value="${p.maxSegments}" style="width:100%;accent-color:var(--accent-solid)" />
                </div>`
              : `<div style="font-size:var(--text-sm);color:var(--fg-secondary)">File .torrent / magnet akan otomatis diproses mesin BitTorrent Mash Brows.</div>`
          }
          <div style="display:flex;gap:8px;justify-content:flex-end;margin-top:2px">
            <button class="btn btn-sm" id="idm-cancel-btn" type="button">Batal</button>
            <button class="btn btn-sm btn-primary" type="submit">${ICONS.download}<span>Mulai Unduh</span></button>
          </div>
        </form>`
      : "";

    const snifferHtml =
      state.detectedMedia.length > 0
        ? `<div class="sniffer-box">
            <div style="display:flex;align-items:center;justify-content:space-between;font-size:var(--text-sm);font-weight:600">
              <span>Terdeteksi di Tab Ini (${state.detectedMedia.length})</span>
              <span style="color:var(--fg-muted);font-weight:400">Media Sniffer</span>
            </div>
            ${state.detectedMedia
              .map(
                (m, idx) => `<div class="sniffer-item">
                  <div style="min-width:0;flex:1">
                    <div style="font-size:var(--text-sm);font-weight:500;white-space:nowrap;overflow:hidden;text-overflow:ellipsis" title="${esc(m.filename)}">${esc(m.filename)}</div>
                    <div class="tabular" style="font-size:var(--text-sm);color:var(--fg-muted)">${esc(m.kind)}${m.sizeBytes > 0 ? ` · ${fmtBytes(m.sizeBytes)}` : ""}</div>
                  </div>
                  <button class="btn btn-sm btn-primary" data-sniff-idx="${idx}" type="button">${ICONS.download}<span>Unduh</span></button>
                </div>`
              )
              .join("")}
          </div>`
        : "";

    elDrawer.innerHTML = `
      <div class="drawer-header">
        <div class="drawer-title">${ICONS.download}<span>Turbo Downloads</span></div>
        <div style="display:flex;gap:4px">
          <button class="btn btn-sm" id="drawer-open-full-dl" type="button">Halaman Penuh</button>
          <button class="icon-btn" id="drawer-close" type="button" aria-label="Tutup panel">${ICONS.close}</button>
        </div>
      </div>
      <div class="drawer-body">
        ${confirmHtml}
        ${snifferHtml}
        <form class="input-row" id="drawer-dl-form" style="margin-bottom:4px">
          <label for="drawer-dl-input" class="sr-only">Alamat unduhan atau tautan magnet</label>
          <input class="field-input" id="drawer-dl-input" type="text" placeholder="URL / magnet:? / .torrent..." />
          <button class="btn btn-primary btn-sm" type="submit">Unduh</button>
        </form>
        <div class="dl-list" id="drawer-dl-list">
          ${renderDownloadCards(state.downloads.items)}
        </div>
      </div>
    `;

    document.getElementById("drawer-close")!.addEventListener("click", () => toggleDrawer("downloads"));
    document.getElementById("drawer-open-full-dl")!.addEventListener("click", async () => {
      toggleDrawer("downloads");
      await openOrActivateInternal("mash://downloads");
    });

    if (p) {
      const segInput = document.getElementById("idm-segs") as HTMLInputElement | null;
      const segVal = document.getElementById("idm-seg-val");
      if (segInput && segVal) {
        segInput.addEventListener("input", () => {
          segVal.textContent = segInput.value;
        });
      }
      document.getElementById("btn-browse-idm-dir")?.addEventListener("click", async () => {
        const dirEl = document.getElementById("idm-dir") as HTMLInputElement;
        const picked = await api.pickFolder("Pilih Folder Simpan Unduhan", dirEl.value.trim() || undefined);
        if (picked) {
          dirEl.value = picked;
        }
      });
      document.getElementById("idm-cancel-btn")!.addEventListener("click", async () => {
        await api.cancelDownloadPrompt(p.promptId);
        state.pendingPrompt = null;
        renderDownloadsIndicator();
        renderDrawer();
      });
      document.getElementById("idm-confirm-form")!.addEventListener("submit", async (e) => {
        e.preventDefault();
        const fname = (document.getElementById("idm-fname") as HTMLInputElement).value.trim();
        const dir = (document.getElementById("idm-dir") as HTMLInputElement).value.trim();
        const segs = segInput ? Number(segInput.value) : p.maxSegments;
        try {
          await api.confirmDownload({
            promptId: p.promptId,
            filename: fname,
            saveDir: dir,
            maxSegments: segs,
          });
          state.pendingPrompt = null;
          renderDownloadsIndicator();
          renderDrawer();
          showToast(`Unduhan dimulai: ${fname || p.filename}`);
        } catch (err) {
          showToast(`Gagal memulai unduhan: ${String(err)}`);
        }
      });
    }

    elDrawer.querySelectorAll<HTMLElement>("[data-sniff-idx]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const item = state.detectedMedia[Number(btn.dataset.sniffIdx)];
        if (item) {
          await api.promptMediaDownload(item);
        }
      });
    });

    const form = document.getElementById("drawer-dl-form") as HTMLFormElement;
    const input = document.getElementById("drawer-dl-input") as HTMLInputElement;
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      const val = input.value.trim();
      if (!val) return;
      try {
        await api.startDownload(val);
        input.value = "";
      } catch (err) {
        showToast(String(err));
      }
    });
    bindDownloadCardActions(document.getElementById("drawer-dl-list")!);
    return;
  }

  if (state.drawer === "vpn") {
    const v = state.vpn;
    const s = state.settings;
    const ip = state.ipInfo;
    const wgBadge = v?.wireguardInstalled
      ? `<span class="status-tag status-done">WireGuard Siap</span>`
      : `<span class="status-tag status-err">WireGuard Belum Ada</span>`;
    const activeWg = v?.activeWgTunnel;

    elDrawer.innerHTML = `
      <div class="drawer-header">
        <div class="drawer-title">${ICONS.vpn}<span>VPN &amp; Privasi</span></div>
        <button class="icon-btn" id="drawer-close" type="button" aria-label="Tutup panel">${ICONS.close}</button>
      </div>
      <div class="drawer-body">
        <!-- Public IP Status Section -->
        <section class="drawer-section">
          <div class="drawer-section-head">
            <h3 class="drawer-section-title">Status Koneksi Publik</h3>
            <button class="btn btn-sm" id="btn-check-ip" type="button" ${state.ipChecking ? "disabled" : ""}>${state.ipChecking ? "Mengecek..." : "Cek IP"}</button>
          </div>
          <div class="dl-meta tabular">
            ${
              ip
                ? `<strong>${esc(ip.ip)}</strong><span>${esc(ip.city)}, ${esc(ip.country)}</span><span>${esc(ip.isp)}</span>`
                : `<span>Klik Cek IP untuk memeriksa lokasi &amp; jalur trafik saat ini.</span>`
            }
          </div>
        </section>

        <!-- Encrypted DNS-over-HTTPS (DoH) -->
        <section class="drawer-section">
          <label class="drawer-section-title" for="vpn-doh-select">DNS Terenkripsi (DoH)</label>
          <div class="setting-hint">Enkripsi kueri DNS langsung di WebView2 (berlaku setelah aplikasi dibuka ulang).</div>
          <select class="field-select" id="vpn-doh-select">
            <option value="cloudflare" ${s?.dohProvider === "cloudflare" ? "selected" : ""}>Cloudflare 1.1.1.1 (Cepat)</option>
            <option value="quad9" ${s?.dohProvider === "quad9" ? "selected" : ""}>Quad9 9.9.9.9 (Privasi)</option>
            <option value="google" ${s?.dohProvider === "google" ? "selected" : ""}>Google 8.8.8.8</option>
            <option value="off" ${s?.dohProvider === "off" ? "selected" : ""}>Matikan (DNS Sistem)</option>
          </select>
        </section>

        <!-- WireGuard Tunnel Manager -->
        <section class="drawer-section">
          <div class="drawer-section-head">
            <h3 class="drawer-section-title">WireGuard VPN (.conf)</h3>
            ${wgBadge}
          </div>
          <div class="setting-hint">Impor profil <code>.conf</code> (WARP, Proton, Mullvad, atau VPS pribadi) lalu hubungkan.</div>
          <form class="input-row" id="wg-import-form" style="margin:4px 0 0">
            <label for="wg-conf-path" class="sr-only">Path file konfigurasi WireGuard</label>
            <input class="field-input" id="wg-conf-path" type="text" placeholder="Path file .conf WireGuard..." />
            <button class="btn btn-sm" id="btn-browse-wg-conf" type="button" title="Cari file .conf" aria-label="Cari file konfigurasi WireGuard">${ICONS.folder}</button>
            <button class="btn btn-sm btn-primary" type="submit">Impor</button>
          </form>
          ${
            !v || v.profiles.length === 0
              ? `<div style="font-size:var(--text-sm);color:var(--fg-muted)">Belum ada profil .conf WireGuard tersimpan.</div>`
              : v.profiles
                  .map((p) => {
                    const isConnected = activeWg === p.name;
                    return `<div style="display:flex;align-items:center;justify-content:space-between;gap:8px;padding-top:8px;border-top:1px solid var(--border-subtle)">
                      <div style="min-width:0">
                        <div style="font-weight:600;font-size:var(--text-base)">${esc(p.name)} ${isConnected ? `<span class="status-tag status-done">Aktif</span>` : ""}</div>
                        <div class="mono" style="font-size:var(--text-sm);color:var(--fg-muted)">${esc(p.endpoint)}</div>
                      </div>
                      <div style="display:flex;gap:4px">
                        ${
                          isConnected
                            ? `<button class="btn btn-sm btn-danger" data-wg-disc="${esc(p.name)}" type="button">Putus</button>`
                            : `<button class="btn btn-sm btn-primary" data-wg-conn="${esc(p.name)}" type="button">Hubungkan</button>`
                        }
                        <button class="btn btn-sm btn-danger" data-wg-del="${esc(p.name)}" type="button" title="Hapus profil" aria-label="Hapus profil ${esc(p.name)}">${ICONS.trash}</button>
                      </div>
                    </div>`;
                  })
                  .join("")
          }
        </section>

        <!-- Per-Browser Proxy Split-Tunnel -->
        <section class="drawer-section">
          <div class="drawer-section-head">
            <label class="drawer-section-title" for="vpn-proxy-toggle">Proxy Khusus Mash Brows</label>
            <input class="toggle-switch" id="vpn-proxy-toggle" type="checkbox" ${s?.vpnMode === "proxy" ? "checked" : ""} />
          </div>
          <div class="setting-hint">Hanya trafik Mash Brows yang melewati proxy lokal (aplikasi Windows lain tetap normal).</div>
          <label for="vpn-proxy-preset" class="sr-only">Preset proxy lokal</label>
          <select class="field-select" id="vpn-proxy-preset">
            <option value="">Pilih Preset Proxy</option>
            <option value="socks5://127.0.0.1:40000">Cloudflare WARP Local Proxy (40000)</option>
            <option value="socks5://127.0.0.1:9050">Tor Local SOCKS5 (9050)</option>
            <option value="http://127.0.0.1:7890">Clash / Sing-box Local (7890)</option>
          </select>
          <div style="display:flex;gap:6px">
            <label for="vpn-proxy-url" class="sr-only">Alamat server proxy</label>
            <input class="field-input" id="vpn-proxy-url" type="text" value="${esc(s?.vpnProxyUrl ?? "socks5://127.0.0.1:40000")}" placeholder="socks5://127.0.0.1:40000" />
            <button class="btn btn-sm btn-primary" id="btn-save-vpn" type="button">Simpan</button>
          </div>
        </section>
      </div>
    `;

    document.getElementById("drawer-close")!.addEventListener("click", () => toggleDrawer("vpn"));

    document.getElementById("btn-check-ip")!.addEventListener("click", async () => {
      state.ipChecking = true;
      renderDrawer();
      try {
        state.ipInfo = await api.checkPublicIp();
      } catch (err) {
        showToast(String(err));
      } finally {
        state.ipChecking = false;
        renderDrawer();
      }
    });

    const preset = document.getElementById("vpn-proxy-preset") as HTMLSelectElement;
    const proxyInput = document.getElementById("vpn-proxy-url") as HTMLInputElement;
    preset.addEventListener("change", () => {
      if (preset.value) proxyInput.value = preset.value;
    });

    const saveVpnPrefs = async () => {
      if (!state.settings) return;
      const proxyOn = (document.getElementById("vpn-proxy-toggle") as HTMLInputElement).checked;
      const doh = (document.getElementById("vpn-doh-select") as HTMLSelectElement).value as AppSettings["dohProvider"];
      const next: AppSettings = {
        ...state.settings,
        dohProvider: doh,
        vpnProxyUrl: proxyInput.value.trim() || "socks5://127.0.0.1:40000",
        vpnMode: proxyOn ? "proxy" : state.settings.activeWgTunnel ? "wireguard" : "off",
      };
      state.settings = await api.updateSettings(next);
      state.vpn = await api.getVpnStatus();
      renderSettingsIndicator();
      showToast("Pengaturan VPN/DoH tersimpan (buka ulang Mash Brows agar argumen jaringan aktif)");
    };

    document.getElementById("btn-save-vpn")!.addEventListener("click", saveVpnPrefs);
    document.getElementById("vpn-doh-select")!.addEventListener("change", saveVpnPrefs);
    document.getElementById("vpn-proxy-toggle")!.addEventListener("change", saveVpnPrefs);

    const wgForm = document.getElementById("wg-import-form") as HTMLFormElement;
    const wgPath = document.getElementById("wg-conf-path") as HTMLInputElement;
    document.getElementById("btn-browse-wg-conf")?.addEventListener("click", async () => {
      const picked = await api.pickFile({
        title: "Pilih File Konfigurasi WireGuard (.conf)",
        filterName: "WireGuard Config",
        extensions: ["conf"],
      });
      if (picked) {
        wgPath.value = picked;
      }
    });
    wgForm.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!wgPath.value.trim()) return;
      try {
        const p = await api.importWgProfile(wgPath.value.trim());
        wgPath.value = "";
        state.vpn = await api.getVpnStatus();
        renderDrawer();
        showToast(`Profil WireGuard "${p.name}" berhasil diimpor`);
      } catch (err) {
        showToast(String(err));
      }
    });

    elDrawer.querySelectorAll<HTMLElement>("[data-wg-conn]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        try {
          state.vpn = await api.connectWgTunnel(btn.dataset.wgConn!);
          state.settings = await api.getSettings();
          renderSettingsIndicator();
          renderDrawer();
          showToast(`WireGuard "${btn.dataset.wgConn}" terhubung`);
        } catch (err) {
          showToast(String(err));
        }
      });
    });

    elDrawer.querySelectorAll<HTMLElement>("[data-wg-disc]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        try {
          state.vpn = await api.disconnectWgTunnel(btn.dataset.wgDisc!);
          state.settings = await api.getSettings();
          renderSettingsIndicator();
          renderDrawer();
          showToast("WireGuard diputus");
        } catch (err) {
          showToast(String(err));
        }
      });
    });

    elDrawer.querySelectorAll<HTMLElement>("[data-wg-del]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        await api.removeWgProfile(btn.dataset.wgDel!);
        state.vpn = await api.getVpnStatus();
        renderDrawer();
      });
    });

    return;
  }

  // Copilot Side Panel
  const s = state.settings;
  const activeModels =
    s?.aiProvider === "ollama"
      ? buildModelOptionsHtml(state.ollamaModels, s.ollamaModel, ["llama3.2"])
      : s?.aiProvider === "openai"
      ? buildModelOptionsHtml(state.openaiModels, s.openaiModel, ["gpt-4o-mini"])
      : buildModelOptionsHtml(state.geminiModels, s?.geminiModel ?? "gemini-2.5-flash", [
          "gemini-2.5-flash",
          "gemini-4-hydrogen",
          "gemini-4-carbon",
        ]);

  const messagesHtml =
    state.chatMessages.length === 0
      ? `<div class="empty-state" style="text-align:left"><strong>Siap membantu di halaman aktif.</strong><p style="margin:6px 0 0;font-size:var(--text-sm)">Saya dapat merangkum isi tab yang sedang dibuka, mengekstrak tautan dokumen/torrent, mengklik elemen, atau mengirim unduhan ke Turbo Engine.</p></div>`
      : state.chatMessages
          .map((m) => {
            const isErr = m.role === "assistant" && m.content.startsWith("Error:");
            const sender =
              m.role === "user"
                ? "Anda"
                : isErr
                ? `${ICONS.alert}<span>Gagal Terhubung</span>`
                : `${ICONS.copilot}<span>Mash Brows Copilot</span>`;
            const body = isErr
              ? `<div class="chat-md"><p>${esc(m.content.replace(/^Error:\s*/, ""))}</p></div>`
              : `<div class="chat-md">${renderMarkdown(m.content)}</div>`;
            const trace =
              m.toolTrace && m.toolTrace.length > 0
                ? `<div class="tool-trace">${m.toolTrace.map((t) => `<span class="tool-pill-trace">${esc(t)}</span>`).join("")}</div>`
                : "";
            const bubbleClass = isErr ? "error" : m.role;
            return `<div class="chat-row ${m.role}"><div class="chat-sender">${sender}</div><div class="chat-bubble ${bubbleClass}">${body}${trace}</div></div>`;
          })
          .join("");

  const thinkingHtml = state.chatBusy
    ? `<div class="chat-row assistant"><div class="chat-sender">${ICONS.copilot}<span>Mash Brows Copilot</span></div><div class="chat-bubble assistant"><div class="thinking-status">${ICONS.spinner}<span>Memproses konteks &amp; jawaban...</span></div></div></div>`
    : "";

  elDrawer.innerHTML = `<div class="drawer-header"><div class="drawer-title">${ICONS.copilot}<span>Copilot</span></div><div style="display:flex;align-items:center;gap:4px"><label for="ai-quick-model" class="sr-only">Pilih model AI aktif</label><select class="copilot-model-select" id="ai-quick-model" title="Ganti model aktif dengan cepat">${activeModels}<option value="__settings__">Pengaturan API...</option></select><button class="icon-btn" id="ai-clear-chat" type="button" title="Bersihkan percakapan" aria-label="Bersihkan percakapan">${ICONS.trash}</button><button class="icon-btn" id="drawer-close" type="button" aria-label="Tutup panel">${ICONS.close}</button></div></div><div class="ai-messages" id="ai-messages-box">${messagesHtml}${thinkingHtml}</div><div class="ai-quick-prompts"><button class="chip-btn" data-quick-prompt="Rangkum poin penting dari halaman web yang sedang saya buka." type="button">Rangkum halaman</button><button class="chip-btn" data-quick-prompt="Cari semua link file PDF, ZIP, atau torrent di halaman ini." type="button">Cari link unduhan</button><button class="chip-btn" data-quick-prompt="Cek status seluruh unduhan saya sekarang." type="button">Cek unduhan</button></div><form class="ai-composer" id="ai-chat-form"><label class="ai-context-row" for="ai-include-ctx"><span>Sertakan konteks tab aktif</span><input class="toggle-switch" id="ai-include-ctx" type="checkbox" ${state.includePageContext ? "checked" : ""} /></label><div class="ai-input-wrap"><label for="ai-input" class="sr-only">Pesan untuk Mash Brows Copilot</label><textarea class="ai-textarea" id="ai-input" rows="2" placeholder="Tanyakan sesuatu atau minta aksi di halaman ini..."></textarea><button class="btn btn-primary" id="ai-send-btn" type="submit" ${state.chatBusy ? "disabled" : ""} aria-label="Kirim pesan">${ICONS.send}</button></div></form>`;

  const msgBox = document.getElementById("ai-messages-box")!;
  msgBox.scrollTop = msgBox.scrollHeight;

  document.getElementById("drawer-close")!.addEventListener("click", () => toggleDrawer("ai"));
  document.getElementById("ai-clear-chat")!.addEventListener("click", () => {
    state.chatMessages = [];
    renderDrawer();
  });
  const quickSel = document.getElementById("ai-quick-model") as HTMLSelectElement;
  quickSel.addEventListener("change", async () => {
    if (quickSel.value === "__settings__") {
      renderDrawer();
      await openOrActivateInternal("mash://settings");
      return;
    }
    if (!state.settings) return;
    const next: AppSettings = { ...state.settings };
    if (next.aiProvider === "ollama") next.ollamaModel = quickSel.value;
    else if (next.aiProvider === "openai") next.openaiModel = quickSel.value;
    else next.geminiModel = quickSel.value;
    state.settings = await api.updateSettings(next);
    showToast(`Model aktif: ${quickSel.value}`);
  });

  const ctxCb = document.getElementById("ai-include-ctx") as HTMLInputElement;
  ctxCb.addEventListener("change", () => {
    state.includePageContext = ctxCb.checked;
  });

  const sendMessage = async (text: string) => {
    const clean = text.trim();
    if (!clean || state.chatBusy) return;
    state.chatMessages.push({ role: "user", content: clean });
    state.chatBusy = true;
    renderDrawer();

    try {
      const reply = await api.aiChat(state.chatMessages, state.includePageContext);
      state.chatMessages.push({
        role: "assistant",
        content: reply.content,
        toolTrace: reply.toolTrace,
      });
    } catch (err) {
      state.chatMessages.push({
        role: "assistant",
        content: `Error: ${String(err)}`,
      });
    } finally {
      state.chatBusy = false;
      renderDrawer();
    }
  };

  elDrawer.querySelectorAll<HTMLElement>("[data-quick-prompt]").forEach((chip) => {
    chip.addEventListener("click", () => sendMessage(chip.dataset.quickPrompt!));
  });

  const form = document.getElementById("ai-chat-form") as HTMLFormElement;
  const textarea = document.getElementById("ai-input") as HTMLTextAreaElement;
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    sendMessage(textarea.value);
  });
  textarea.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      sendMessage(textarea.value);
    }
  });
}

// ---------------------------------------------------------------------------
// Bootstrap
// ---------------------------------------------------------------------------

async function boot() {
  mountChromeIcons();
  bindChromeEvents();

  const [tabs, downloads, extensions, chromeProfiles, settings, adblock, vpn] = await Promise.all([
    api.listTabs(),
    api.getDownloads(),
    api.listExtensions(),
    api.listChromeProfiles().catch(() => []),
    api.getSettings(),
    api.getAdblockStatus(),
    api.getVpnStatus(),
  ]);

  state.tabs = tabs;
  state.downloads = downloads;
  state.extensions = extensions;
  state.chromeProfiles = chromeProfiles;
  state.settings = settings;
  state.adblock = adblock;
  state.vpn = vpn;
  state.geminiModels = settings.cachedGeminiModels ?? [];
  state.openaiModels = settings.cachedOpenaiModels ?? [];
  state.ollamaModels = settings.cachedOllamaModels ?? [];

  applyTheme(settings.theme);
  renderTabs();
  renderDownloadsIndicator();
  renderSettingsIndicator();

  await api.onTabsUpdated(async (nextTabs) => {
    state.tabs = nextTabs;
    const [ab, media] = await Promise.all([api.getAdblockStatus(), api.getDetectedMedia()]);
    state.adblock = ab;
    state.detectedMedia = media;
    renderTabs();
    renderDownloadsIndicator();
    if (state.drawer === "downloads") renderDrawer();
  });

  await api.onDownloadsUpdated((snap) => {
    state.downloads = snap;
    renderDownloadsIndicator();
  });

  await api.onDownloadPrompt((prompt) => {
    state.pendingPrompt = prompt;
    if (state.drawer !== "downloads") {
      toggleDrawer("downloads");
    } else {
      renderDrawer();
    }
    renderDownloadsIndicator();
  });

  await api.onMediaDetected(async (ev) => {
    if (activeTab()?.id === ev.tabId) {
      state.detectedMedia = await api.getDetectedMedia(ev.tabId);
      renderDownloadsIndicator();
      if (state.drawer === "downloads") renderDrawer();
    }
  });

  await api.onDownloadIntercepted((item) => {
    showToast(`Turbo Download dimulai: ${item.name}`);
  });

  await api.onAdblockHit((hit) => {
    state.adblock.totalBlocked = hit.totalCount;
    const t = state.tabs.find((tab) => tab.id === hit.tabId);
    if (t) t.blockedCount = hit.tabCount;
    renderShield();
  });

  await api.onExtensionsUpdated((list) => {
    state.extensions = list;
    if (activeTab()?.url === "mash://extensions") renderExtensionsPage();
  });

  await api.onSettingsUpdated((nextSettings) => {
    state.settings = nextSettings;
    applyTheme(nextSettings.theme);
    renderSettingsIndicator();
  });
}

boot();
