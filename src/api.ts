import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export interface TabInfo {
  id: string;
  title: string;
  url: string;
  isInternal: boolean;
  loading: boolean;
  sleeping: boolean;
  blockedCount: number;
  active: boolean;
}

export interface SegmentView {
  id: number;
  start: number;
  current: number;
  end: number;
  done: boolean;
}

export interface DownloadItem {
  id: string;
  kind: "http" | "torrent";
  name: string;
  url: string;
  savePath: string;
  totalBytes: number;
  downloadedBytes: number;
  speedBps: number;
  uploadSpeedBps: number;
  peers: number;
  activeWorkers: number;
  state: "queued" | "downloading" | "paused" | "completed" | "error";
  error?: string | null;
  segments: SegmentView[];
  createdAt: number;
  torrentId?: number | null;
}

export interface DownloadsSnapshot {
  items: DownloadItem[];
  totalSpeedBps: number;
  activeCount: number;
}

export interface DownloadPromptView {
  promptId: string;
  kind: "http" | "torrent";
  url: string;
  filename: string;
  totalBytes: number;
  mime: string;
  saveDir: string;
  maxSegments: number;
  hasCookies: boolean;
}

export interface DetectedMediaItem {
  url: string;
  filename: string;
  mime: string;
  sizeBytes: number;
  referer?: string | null;
  kind: "video" | "audio" | "torrent" | "document" | "file";
}

export interface AiConnectionCheck {
  ok: boolean;
  provider: string;
  model: string;
  statusText: string;
  latencyMs: number;
  models: string[];
}

export interface ExtensionInfo {
  id: string;
  webviewId?: string | null;
  name: string;
  version: string;
  description: string;
  path: string;
  enabled: boolean;
  popupPath?: string | null;
  sourceChromeId?: string | null;
  iconDataUrl?: string | null;
}

export interface ChromeProfileSummary {
  profileDir: string;
  displayName: string;
  extensionCount: number;
}

export interface ChromeImportReport {
  profileDir: string;
  imported: ExtensionInfo[];
  skipped: string[];
  errors: string[];
}

export interface AppSettings {
  theme: "dark" | "light";
  searchEngine: "google" | "duckduckgo" | "bing";
  homepage: string;
  downloadDir: string;
  maxHttpSegments: number;
  interceptDownloads: boolean;
  adblockEnabled: boolean;
  adblockWhitelist: string[];
  aiProvider: "gemini" | "openai" | "ollama";
  geminiApiKey: string;
  geminiModel: string;
  openaiBaseUrl: string;
  openaiApiKey: string;
  openaiModel: string;
  openaiApiMode: "auto" | "responses" | "chat_completions";
  ollamaUrl: string;
  ollamaModel: string;
  cachedGeminiModels: string[];
  cachedOpenaiModels: string[];
  cachedOllamaModels: string[];
  memorySaverEnabled: boolean;
  tabSleepMinutes: number;
  vpnMode: "off" | "proxy" | "wireguard";
  vpnProxyUrl: string;
  activeWgTunnel?: string | null;
  dohProvider: "off" | "cloudflare" | "quad9" | "google";
  agentBridgeEnabled: boolean;
  agentBridgePort: number;
  agentBridgeToken: string;
  cdpEnabled: boolean;
  cdpPort: number;
}

export interface ChatMessage {
  role: "user" | "assistant";
  content: string;
  toolTrace?: string[];
}

export interface AiReply {
  content: string;
  toolTrace: string[];
  provider: string;
  model: string;
}

export interface AdblockStatus {
  enabled: boolean;
  totalBlocked: number;
  activeWhitelisted: boolean;
  activeHost?: string | null;
}

export interface WireGuardProfile {
  name: string;
  path: string;
  endpoint: string;
  address: string;
  dns: string;
}

export interface VpnStatus {
  mode: "off" | "proxy" | "wireguard";
  dohProvider: string;
  proxyUrl: string;
  activeWgTunnel?: string | null;
  wireguardInstalled: boolean;
  warpCliInstalled: boolean;
  profiles: WireGuardProfile[];
}

export interface PublicIpInfo {
  ip: string;
  country: string;
  city: string;
  isp: string;
  viaProxy: boolean;
}

export const api = {
  // Window
  minimizeWindow: () => getCurrentWindow().minimize(),
  toggleMaximizeWindow: () => getCurrentWindow().toggleMaximize(),
  closeWindow: () => getCurrentWindow().close(),

  // Tabs & Navigation
  listTabs: () => invoke<TabInfo[]>("list_tabs"),
  createTab: (url?: string, activate = true) =>
    invoke<TabInfo>("create_tab", { url: url ?? null, activate }),
  navigateTab: (input: string, tabId?: string) =>
    invoke<TabInfo>("navigate_tab", { tabId: tabId ?? null, input }),
  activateTab: (tabId: string) => invoke<void>("activate_tab", { tabId }),
  closeTab: (tabId: string) => invoke<void>("close_tab", { tabId }),
  sleepTab: (tabId: string) => invoke<void>("sleep_tab", { tabId }),
  sleepInactiveTabs: () => invoke<number>("sleep_inactive_tabs"),
  goBack: () => invoke<void>("go_back"),

  // VPN, WireGuard & DoH
  getVpnStatus: () => invoke<VpnStatus>("get_vpn_status"),
  importWgProfile: (path: string) => invoke<WireGuardProfile>("import_wg_profile", { path }),
  removeWgProfile: (name: string) => invoke<void>("remove_wg_profile", { name }),
  connectWgTunnel: (name: string) => invoke<VpnStatus>("connect_wg_tunnel", { name }),
  disconnectWgTunnel: (name?: string) =>
    invoke<VpnStatus>("disconnect_wg_tunnel", { name: name ?? null }),
  checkPublicIp: () => invoke<PublicIpInfo>("check_public_ip"),
  goForward: () => invoke<void>("go_forward"),
  reloadTab: () => invoke<void>("reload_tab"),
  openDevtools: () => invoke<void>("open_devtools"),
  setViewportLayout: (opts: { topInset?: number; rightInset?: number; hideContent?: boolean }) =>
    invoke<void>("set_viewport_layout", opts),

  // AdBlocker
  getAdblockStatus: () => invoke<AdblockStatus>("get_adblock_status"),
  toggleSiteWhitelist: (host: string) => invoke<boolean>("toggle_site_whitelist", { host }),

  // Turbo Downloads & BitTorrent
  getDownloads: () => invoke<DownloadsSnapshot>("get_downloads"),
  startDownload: (url: string, filename?: string) =>
    invoke<DownloadItem>("start_download", { url, filename: filename ?? null }),
  confirmDownload: (opts: {
    promptId: string;
    filename?: string;
    saveDir?: string;
    maxSegments?: number;
  }) =>
    invoke<DownloadItem>("confirm_download", {
      promptId: opts.promptId,
      filename: opts.filename ?? null,
      saveDir: opts.saveDir ?? null,
      maxSegments: opts.maxSegments ?? null,
    }),
  cancelDownloadPrompt: (promptId: string) =>
    invoke<void>("cancel_download_prompt", { promptId }),
  getDetectedMedia: (tabId?: string) =>
    invoke<DetectedMediaItem[]>("get_detected_media", { tabId: tabId ?? null }),
  promptMediaDownload: (item: DetectedMediaItem) =>
    invoke<DownloadPromptView>("prompt_media_download", {
      url: item.url,
      filename: item.filename,
      sizeBytes: item.sizeBytes,
      mime: item.mime,
      referer: item.referer ?? null,
    }),
  pauseDownload: (id: string) => invoke<void>("pause_download", { id }),
  resumeDownload: (id: string) => invoke<void>("resume_download", { id }),
  removeDownload: (id: string, deleteFiles = false) =>
    invoke<void>("remove_download", { id, deleteFiles }),
  revealInExplorer: (path: string) => invoke<void>("reveal_in_explorer", { path }),
  pickFolder: (title?: string, initialDir?: string) =>
    invoke<string | null>("pick_folder", {
      title: title ?? null,
      initialDir: initialDir ?? null,
    }),
  pickFile: (opts?: {
    title?: string;
    filterName?: string;
    extensions?: string[];
    initialDir?: string;
  }) =>
    invoke<string | null>("pick_file", {
      title: opts?.title ?? null,
      filterName: opts?.filterName ?? null,
      extensions: opts?.extensions ?? null,
      initialDir: opts?.initialDir ?? null,
    }),

  // Extensions
  listExtensions: () => invoke<ExtensionInfo[]>("list_extensions"),
  listChromeProfiles: () => invoke<ChromeProfileSummary[]>("list_chrome_profiles"),
  importChromeProfileExtensions: (profileDir: string) =>
    invoke<ChromeImportReport>("import_chrome_profile_extensions", { profileDir }),
  installExtension: (path: string) => invoke<ExtensionInfo>("install_extension", { path }),
  toggleExtension: (id: string, enabled: boolean) =>
    invoke<ExtensionInfo>("toggle_extension", { id, enabled }),
  removeExtension: (id: string) => invoke<void>("remove_extension", { id }),
  openExtensionPopup: (id: string) => invoke<TabInfo>("open_extension_popup", { id }),

  // AI Copilot
  aiChat: (history: ChatMessage[], includePageContext = true) =>
    invoke<AiReply>("ai_chat", { history, includePageContext }),
  listGeminiModels: (apiKey?: string) =>
    invoke<string[]>("list_gemini_models", { apiKey: apiKey ?? null }),
  testAiConnection: (overrideSettings?: AppSettings) =>
    invoke<AiConnectionCheck>("test_ai_connection", {
      overrideSettings: overrideSettings ?? null,
    }),
  listOllamaModels: (url?: string) => invoke<string[]>("list_ollama_models", { url: url ?? null }),
  listOpenaiModels: (baseUrl?: string, apiKey?: string) =>
    invoke<string[]>("list_openai_models", {
      baseUrl: baseUrl ?? null,
      apiKey: apiKey ?? null,
    }),

  // Settings & Bridge
  getSettings: () => invoke<AppSettings>("get_settings"),
  updateSettings: (next: AppSettings) => invoke<AppSettings>("update_settings", { next }),
  getBridgeInfo: () => invoke<Record<string, unknown>>("get_bridge_info"),

  // Events
  onTabsUpdated: (cb: (tabs: TabInfo[]) => void): Promise<UnlistenFn> =>
    listen<TabInfo[]>("tabs-updated", (e) => cb(e.payload)),
  onDownloadsUpdated: (cb: (snap: DownloadsSnapshot) => void): Promise<UnlistenFn> =>
    listen<DownloadsSnapshot>("downloads-updated", (e) => cb(e.payload)),
  onDownloadIntercepted: (cb: (item: DownloadItem) => void): Promise<UnlistenFn> =>
    listen<DownloadItem>("download-intercepted", (e) => cb(e.payload)),
  onDownloadPrompt: (cb: (prompt: DownloadPromptView) => void): Promise<UnlistenFn> =>
    listen<DownloadPromptView>("download-prompt", (e) => cb(e.payload)),
  onMediaDetected: (
    cb: (data: { tabId: string; count: number }) => void
  ): Promise<UnlistenFn> => listen("media-detected", (e) => cb(e.payload as never)),
  onAdblockHit: (
    cb: (data: { tabId: string; tabCount: number; totalCount: number }) => void
  ): Promise<UnlistenFn> => listen("adblock-hit", (e) => cb(e.payload as never)),
  onExtensionsUpdated: (cb: (list: ExtensionInfo[]) => void): Promise<UnlistenFn> =>
    listen<ExtensionInfo[]>("extensions-updated", (e) => cb(e.payload)),
  onSettingsUpdated: (cb: (s: AppSettings) => void): Promise<UnlistenFn> =>
    listen<AppSettings>("settings-updated", (e) => cb(e.payload)),
};
