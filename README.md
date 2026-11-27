<p align="center">
  <img src="src/assets/mash-brow-icon.png" width="120" alt="Mash Brows Logo" />
</p>

<h1 align="center">Mash Brows</h1>

<hr />

<p align="center">
  <b>Lightweight Native Desktop Browser &amp; Multi-Segment Download Workbench</b><br />
  Peramban desktop ringan berbasis Rust + Tauri v2 (Multi-Webview WebView2) dengan AdBlocker native, Turbo Downloader multi-segmen ala IDM + BitTorrent, pemuat ekstensi Chrome/Edge, AI Copilot, dan jembatan MCP opsional.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/CORE-RUST%20%2B%20TAURI%20v2-0c1017?style=for-the-badge&logo=tauri&logoColor=white&labelColor=1e293b" alt="Tauri v2" />
  <img src="https://img.shields.io/badge/FRONTEND-VANILLA%20TS%20%2B%20VITE-0c1017?style=for-the-badge&logo=typescript&logoColor=white&labelColor=1e293b" alt="TypeScript" />
  <img src="https://img.shields.io/badge/PLATFORM-WINDOWS%2011%20%2F%20WEBVIEW2-0c1017?style=for-the-badge&labelColor=1e293b" alt="Windows" />
  <img src="https://img.shields.io/badge/LICENSE-MIT-0c1017?style=for-the-badge&labelColor=1e293b" alt="MIT License" />
</p>

<br />

---

## Fitur Utama

- **Antarmuka Minimalis Cepat:** Strip tab horizontal, omnibox pintar (`Ctrl+T`, `Ctrl+W`, `Ctrl+L`, `Ctrl+R`, `Ctrl+J`, `Ctrl+Shift+A`, `F12`), tema Gelap/Terang, dan ikonografi 100% SVG murni.
- **Native AdBlocker Terintegrasi:** Pemblokiran tingkat jaringan melalui `WebResourceRequested` lengkap dengan saklar *whitelist* per situs dan penghitung iklan terblokir secara langsung.
- **All-in-One Turbo Downloader:**
  - Interseptor unduhan native WebView2 (`DownloadStarting`).
  - **Engine HTTP Multi-Segmen Dinamis ala IDM:** Hingga 16 worker paralel dengan *in-flight work stealing*, jeda/lanjutkan (*pause/resume*), dan visualisasi bilah segmen waktu nyata.
  - **Engine BitTorrent & Magnet Bawaan (`librqbit`):** Terpadu langsung dalam panel Unduhan yang sama.
- **Pemuat Ekstensi Chrome & Edge:** Instalasi folder *unpacked* maupun arsip `.crx` / `.zip` langsung ke profil WebView2.
- **Panel Samping AI Copilot Native (`Ctrl+Shift+A`):** Mendukung **Gemini API** maupun **Ollama Lokal** lengkap dengan *browser tool-calling* (membaca tab aktif, mengekstrak tautan, klik/isi elemen, hingga memicu Turbo Download).
- **Antigravity MCP Bridge (Default Nonaktif):** Jembatan HTTP lokal berbasis *bearer-token* (`127.0.0.1:17373`), server MCP stdio tanpa dependensi (`mcp-server/mashbrow-mcp.mjs`), serta opsi port CDP jarak jauh (`9222`).

---

## Cara Menjalankan & Build

```powershell
npm.cmd install
npm.cmd run tauri dev     # Mode pengembangan
npm.cmd run tauri build   # Kompilasi binary rilis Windows (.exe + installer)
```

---

## Lisensi

Proyek ini dirilis di bawah lisensi **MIT**.
