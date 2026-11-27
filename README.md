<p align="center">
  <a href="https://github.com/maulana-mash/Mash-Brows">
    <img src="src/assets/mash-brow-icon.png" alt="Logo Mash Brows" width="140" />
  </a>
</p>

<h1 align="center">Mash Brows</h1>

<p align="center">
  <strong>Peramban Desktop Native Ringan &amp; Multi-Segment Download Workbench untuk Windows</strong><br />
  Dibangun menggunakan Rust + Tauri v2 (Multi-Webview WebView2) dan Vanilla TypeScript, dilengkapi Native AdBlocker, Turbo Downloader multi-segmen ala IDM + BitTorrent, pemuat ekstensi Chrome/Edge, AI Copilot, serta jembatan MCP opsional.
</p>

<p align="center">
  <a href="https://github.com/maulana-mash/Mash-Brows/releases/latest">
    <img src="https://img.shields.io/badge/UNDUH-RILIS%20TERBARU-0c1017?style=for-the-badge&logo=windows&logoColor=white&labelColor=1e293b" alt="Unduh Rilis Terbaru" />
  </a>
  <img src="https://img.shields.io/badge/CORE-RUST%20%2B%20TAURI%20v2-0c1017?style=for-the-badge&logo=tauri&logoColor=white&labelColor=1e293b" alt="Tauri v2" />
  <img src="https://img.shields.io/badge/UI-VANILLA%20TS%20%2B%20VITE-0c1017?style=for-the-badge&logo=typescript&logoColor=white&labelColor=1e293b" alt="TypeScript" />
  <img src="https://img.shields.io/badge/LISENSI-MIT-0c1017?style=for-the-badge&labelColor=1e293b" alt="Lisensi MIT" />
</p>

<p align="center">
  <a href="#pratinjau-antarmuka">Pratinjau</a> &bull;
  <a href="#fitur-utama">Fitur Utama</a> &bull;
  <a href="#pintasan-keyboard">Pintasan</a> &bull;
  <a href="#arsitektur--tech-stack">Arsitektur</a> &bull;
  <a href="#kompilasi-dari-kode-sumber">Kompilasi</a> &bull;
  <a href="#lisensi">Lisensi</a>
</p>

---

## Pratinjau Antarmuka

<p align="center">
  <img src="assets/screenshots/mash-brows-ui.png" alt="Pratinjau Bilah Chrome Minimalis Mash Brows" width="840" />
</p>

<p align="center">
  <sub>Tampilan bilah tab minimalis, omnibox cerdas dengan penghitung AdBlocker, akses cepat Turbo Downloads, dan saklar panel samping AI Copilot.</sub>
</p>

---

## Fitur Utama

1. **Antarmuka Minimalis & Ringan:**
   - Strip tab horizontal klasik, omnibox pintar yang mendukung URL, pencarian, dan tautan `magnet:?`, pergantian tema Gelap/Terang instan, serta ikonografi 100% SVG murni.
2. **Native AdBlocker Tingkat Jaringan:**
   - Memblokir permintaan iklan langsung pada lapisan `WebResourceRequested` WebView2 lengkap dengan saklar *whitelist* per situs dan indikator jumlah permintaan terblokir secara langsung.
3. **All-in-One Turbo Downloader:**
   - **Interseptor Unduhan Native:** Menangkap unduhan WebView2 (`DownloadStarting`) secara otomatis.
   - **Engine HTTP Multi-Segmen ala IDM:** Hingga 16 worker paralel dengan *in-flight work stealing*, jeda/lanjutkan (*pause/resume*), serta visualisasi bilah progres per segmen secara waktu nyata.
   - **Engine BitTorrent & Magnet Bawaan (`librqbit`):** Unduh berkas torrent maupun magnet link langsung di panel Unduhan yang sama.
4. **Pemuat Ekstensi Chrome & Edge:**
   - Mendukung pemasangan folder ekstensi *unpacked* maupun arsip `.crx` / `.zip` langsung ke profil WebView2.
5. **Panel Samping AI Copilot Native:**
   - Bebas beralih antara **Gemini API** dan **Ollama Lokal**, dilengkapi *browser tool-calling* native untuk membaca tab aktif, mengekstrak tautan, mengisi formulir, dan memicu Turbo Download.
6. **Antigravity MCP Bridge (Default Nonaktif):**
   - Menyediakan jembatan HTTP lokal berbasis *bearer-token* (`127.0.0.1:17373`), server MCP stdio tanpa dependensi (`mcp-server/mashbrow-mcp.mjs`), dan opsi port CDP jarak jauh (`9222`) untuk otomasi agen.

---

## Pintasan Keyboard

| Pintasan | Tindakan |
|---|---|
| `Ctrl + T` | Buka tab baru |
| `Ctrl + W` | Tutup tab aktif |
| `Ctrl + L` | Fokus ke omnibox / bilah alamat |
| `Ctrl + R` | Muat ulang halaman aktif |
| `Ctrl + J` | Buka panel Turbo Downloads & Torrent |
| `Ctrl + Shift + A` | Buka / tutup panel samping AI Copilot |
| `F12` | Buka Developer Tools |

---

## Arsitektur & Tech Stack

- **Runtime Desktop:** Rust + Tauri v2 (Multi-Webview WebView2 di Windows 11)
- **Antarmuka Chrome:** Vanilla TypeScript 5.8 + Vite 6 + CSS Design Tokens (`DESIGN.md`)
- **Engine Unduhan:** Multi-segment async HTTP worker + `librqbit` (BitTorrent/Magnet)
- **Integrasi AI & Otomasi:** Gemini API / Ollama Local + `mcp-server/mashbrow-mcp.mjs`

---

## Kompilasi dari Kode Sumber

### Prasyarat
- Windows 10/11 dengan Microsoft Edge WebView2 Runtime
- Rust toolchain terbaru (`cargo`) & Node.js 20+

### Langkah Build
```powershell
git clone https://github.com/maulana-mash/Mash-Brows.git
cd Mash-Brows
npm.cmd install
npm.cmd run tauri dev     # Menjalankan mode pengembangan
npm.cmd run tauri build   # Kompilasi binary rilis Windows (.exe + installer)
```

---

## Lisensi

Proyek ini dirilis di bawah lisensi **MIT**.
