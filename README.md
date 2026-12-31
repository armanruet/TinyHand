<p align="center">
  <img src="packaging/icon_source.png" width="128" height="128" alt="TinyHand App Icon" />
</p>

<h1 align="center">TinyHand</h1>

<p align="center">
  <strong>Ultra-low-RAM, 100% offline Push-to-Talk dictation for macOS (English &amp; Bengali)</strong><br/>
  Pure Rust + native AppKit • Powered exclusively by <a href="https://github.com/dkaraush/tinyasr">tinyasr</a> • Zero WebView • Zero History
</p>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-Apple%20Silicon%20(13%2B)-1C1C21?style=flat-square&logo=apple&logoColor=white" alt="macOS Apple Silicon" />
  <img src="https://img.shields.io/badge/Rust-Pure%20Native-C67A9F?style=flat-square&logo=rust&logoColor=white" alt="Pure Rust" />
  <img src="https://img.shields.io/badge/Idle%20RAM-~14%20MiB-2E7D32?style=flat-square" alt="Idle RAM ~14 MiB" />
  <img src="https://img.shields.io/badge/Offline-100%25%20Local-44444E?style=flat-square" alt="100% Local" />
  <img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="MIT License" />
</p>

---

Hold a global shortcut (default **`Right Option + ,`**), speak in **English** or **Bengali (বাংলা)**, release—and TinyHand transcribes locally on CPU and pastes straight into your active app.

## Why I Moved from Handy to TinyHand

[Handy](https://github.com/cjpais/Handy) is a fantastic open-source dictation app that inspired TinyHand's workflow and UI. However, two real-world constraints pushed me to build a ground-up Rust + `tinyasr` alternative:

1. **Memory Footprint (WebView + Multi-GB Models):** Handy runs on Tauri (keeping a WebView resident) with Whisper/Parakeet models that take **500 MiB–2+ GiB** in RAM/VRAM—creating a hard tradeoff between gigabytes of idle RAM and slow cold reloads on 8–16 GB MacBooks.
2. **Bengali (বাংলা) Dictation:** Handy currently notes *"No model recognizes Bangla well yet."* Meanwhile, `tinyasr`'s **34.2 MiB INT4** Bengali model delivers state-of-the-art offline accuracy on CPU—outperforming Apple Speech by a wide margin.

### Measured Comparison (Apple Silicon macOS)

| Metric | Handy *(Tauri + Whisper/Parakeet)* | TinyHand *(Pure Rust + TinyASR)* |
|---|---|---|
| **Idle RAM (unloaded)** | ~150–300 MiB *(WebView)* | **~14–16 MiB** *(0 wakeups/sec)* |
| **Active Dictation RAM** | ~800 MiB – 2.5+ GiB | **~84–90 MiB** *(single INT4 pack)* |
| **Settings UI RAM when closed** | Stays resident | **0 MiB** *(ephemeral process exits)* |
| **Model Download Size** | ~400 MB – 1.5+ GB | **~32–36 MiB** per pack |
| **Cold Load Latency** | Multi-second reload | **~120–160 ms** *(overlaps mic start)* |
| **App Binary Size** | ~100+ MB | **1.7 MB** daemon + **5.4 MB** UI |
| **Transcript Persistence** | Local history DB | **Zero** *(nothing ever saved to disk)* |
| **Bengali (বাংলা) Support** | Limited / not well supported | **9.9 WER / 2.6 CER** *(Common Voice 17)* |

### Why TinyASR Excels at Bengali (Official `tinyasr` Benchmarks)

| Language | Model Size | TinyASR (FLEURS WER / CER) | Apple Speech (FLEURS) | TinyASR (Common Voice 17) | Apple Speech (CV17) |
|---|---:|---:|---:|---:|---:|
| **Bengali (বাংলা)** | **34.2 MiB** | **14.4 / 4.6** | 71.4 / 19.8 | **9.9 / 2.6** | 69.3 / 19.1 |
| **English** | **31.9 MiB** | **7.8 / 3.4** | 7.4 / 3.2 | **13.5 / 6.6** | 11.7 / 5.8 |

---

## Memory-First Architecture

macOS's system allocator (`libsystem_malloc`) retains freed heap magazines after dropping large model allocations in-process. TinyHand solves this by splitting into **three clean process roles**:

```mermaid
flowchart LR
    subgraph Daemon["tinyhand Daemon (~14 MiB idle, 0 wakeups/s)"]
        Tray["Native Menu Bar Icon"]
        HK["CGEventTap Push-to-Talk"]
        Mic["On-Demand CoreAudio Mic"]
        HUD["Floating NSPanel HUD (destroyed on hide)"]
        Paste["Clipboard-Safe Paste (Transient)"]
    end

    subgraph Worker["tinyhand --worker (~55-90 MiB active)"]
        ASR["1x INT4 .tzf Pack + Silero VAD + opt TinyPar"]
        LID["Lazy TinyLID (loaded & dropped on detect)"]
    end

    subgraph UI["tinyhand-ui (0 MiB when closed)"]
        GUI["Settings • Models (SHA-256) • Advanced"]
    end

    HK --> Mic --> Worker
    Worker --> HUD
    Worker --> Paste
    Tray -- "Spawn on click" --> UI
```

- **Guaranteed RAM Reclamation:** When the idle timer expires (or when auto-switching English ↔ Bengali), the worker process exits—returning 100% of model RAM to macOS immediately.
- **Zero Perceived Cold Start:** Holding your shortcut starts microphone capture and HUD instantly while the worker loads in parallel (~140 ms).
- **Ephemeral UI:** Opening **Settings** or **Models** spawns `tinyhand-ui`; closing the window terminates it completely.

---

## Key Features

- **Push-to-Talk (`Hold`) with Side-Aware Chords:** Hold `Right Option + ,` (or record any chord / single modifier like `Right Option` or `Fn`), speak, release to paste. Swallows the chord so no stray `≤`/`≥` is typed.
- **English, Bengali & Auto (EN / BN):** Switch manually from the menu bar or enable **Auto** mode (uses lazy-loaded `TinyLID` to route between English and Bengali automatically while keeping only one pack in RAM).
- **Custom Hotwords & Paragraphing:** Boost domain names/jargon via `tinyasr` context biasing and auto-format long dictations (>300 chars) via `TinyPar`.
- **Non-Focus-Stealing Native HUD:** Translucent CoreGraphics pill with live waveform + optional live English/Bengali preview text; backing store is destroyed the instant you release.
- **Privacy & Security by Default:** Zero transcript history, zero telemetry, `org.nspasteboard.TransientType` clipboard markers, automatic clipboard restore, `0700`/`0600` local socket permissions, and SHA-256 verified HTTPS model downloads. See [SECURITY.md](SECURITY.md).

---

## Installation & Quick Start

### Option 1: Download Pre-Built Release
1. Download `TinyHand-v0.1.0-macos-arm64.zip` from the [**Releases**](https://github.com/<armanruet>/TinyHand/releases) page and verify its `.sha256` checksum.
2. Unzip and move **`TinyHand.app`** to `/Applications`.
3. **First Launch (Ad-Hoc Signed Build):** Because releases are currently ad-hoc signed (without a paid Apple Developer ID), macOS Gatekeeper may block the first open. Run once in Terminal:
   ```bash
   xattr -dr com.apple.quarantine /Applications/TinyHand.app
   open /Applications/TinyHand.app
   ```
4. Click the TinyHand icon in your menu bar → **Settings…** to:
   - Grant **Accessibility** and **Microphone** permissions.
   - Open the **Models** tab and click **Download Missing** to fetch the SHA-256 verified TinyASR models (~75 MiB total).
5. Click any text box, hold **`Right Option + ,`**, speak, and release.

### Option 2: Build from Source
Requires macOS 13+ (Apple Silicon recommended), Xcode Command Line Tools, and Rust 1.85+ (edition 2024):

```bash
git clone https://github.com/<armanruet>/TinyHand.git
cd TinyHand
./scripts/bundle_macos.sh
open dist/TinyHand.app
```

To package a versioned GitHub Release `.zip` + `.sha256`:
```bash
./scripts/release_macos.sh
# Optional Apple Developer ID signing:
# SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" ./scripts/release_macos.sh
```

### CLI Control
```bash
/Applications/TinyHand.app/Contents/MacOS/tinyhand --ctl status
/Applications/TinyHand.app/Contents/MacOS/tinyhand --ctl lang en   # en | bn | auto
/Applications/TinyHand.app/Contents/MacOS/tinyhand --ctl unload
/Applications/TinyHand.app/Contents/MacOS/tinyhand --ctl quit
```

---

## Credits & License

- TinyHand is licensed under the **[MIT License](LICENSE)**.
- Speech recognition is powered exclusively by **[dkaraush/tinyasr](https://github.com/dkaraush/tinyasr)** (Apache-2.0) and **[Silero VAD](https://github.com/snakers4/silero-vad)** (MIT).
- Inspired by **[cjpais/Handy](https://github.com/cjpais/Handy)** (MIT). See [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) for full attribution.
