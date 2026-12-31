**English** | [Português (Brasil)](README.pt-BR.md)

# Zoom Automatic

A native Linux desktop utility built with **Rust** and **Slint** featuring a macOS-inspired dark interface that automates dynamic camera cuts (*punch-in* and *smooth zoom*) based on speech pauses and keeps the speaker framed using facial detection.

Rewritten in Rust for **v2.0.0**, **Zoom Automatic** streams raw frames directly between `ffmpeg` and Rust in a single pass—avoiding intermediate video files on disk—preserves the original audio track without re-encoding, and exports an edit-ready `.mp4` compatible with any video editor (including sandboxed Flatpak and AppImage builds).

---

## Features

* **Single-Pass Native Pipeline:** Pipes decoded `rgb24` frames straight from FFmpeg into Rust and back into the H.264 encoder, using parallel Catmull-Rom bicubic scaling (`rayon`) for exports without writing temporary `.mp4` files.
* **Automatic Speech Pause Detection:** Analyzes the audio track via FFmpeg (`silencedetect`, `-32dB`, minimum `0.25s` silence) to place zoom transitions at natural pauses between sentences.
* **Face Lock (Auto-Framing):** Supports native Rust facial detection via `rustface` (optional `seeta_fd_frontal_v1.0.bin` model). When the model file is not present, it falls back gracefully to an upper-center anchor `(0.5, 0.40)`.
* **Fast 30-Second Preview Tab:** Builds an in-memory JPEG proxy cache of the first 30 seconds (up to `560×315`, capped at `24 fps`, typically ~18–25 MB of RAM) for smooth wall-clock-synced playback, interactive timeline scrubbing, cut-to-cut navigation, and an optional **Crop Guide** overlay (dimmed outer frame, blue crop box, and green anchor crosshair).
* **Two Movement Styles:**
  * **Punch (`Corte Seco`):** Instant jump cut between wide (`1.0x`) and zoomed framing.
  * **Smooth (`Suave`):** Progressive zoom-in and zoom-out using an *ease-in-out* curve (`0.35s` ramp).
* **Adjustable Controls:** Native steppers for **Zoom** (`1.10x`–`1.60x`, step `0.02x`, default `1.22x`) and **Interval** (`1.5s`–`10.0s`, step `0.5s`, default `3.5s`), plus native OS file pickers (`rfd`) with overwrite protection.
* **Flexible Export:** Toggle between rendering the **full video** or only the **30-second preview clip** in H.264 (`libx264`, `-preset fast`, `-crf 18`, `yuv420p`, auto-padded to even dimensions) with direct audio stream copy (`-c:a copy`).

---

## Dependencies

### 1. Running the Pre-Compiled Linux Binary (`zoom-automatic`)
The native release binary has no Python or runtime framework dependencies. Only **FFmpeg** (which includes `ffprobe`) is required on your system:

* **Ubuntu / Debian / Linux Mint:**
  ```bash
  sudo apt update && sudo apt install -y ffmpeg
  ```
* **Fedora:**
  ```bash
  sudo dnf install -y ffmpeg
  ```
* **Arch Linux:**
  ```bash
  sudo pacman -S ffmpeg
  ```

### 2. Building from Source
In addition to **FFmpeg** (`ffprobe`), building locally requires:

* **Rust toolchain** (`rustc` and `cargo`, installed via [rustup](https://rustup.rs/)).
* **Linux build & windowing libraries** (package names vary by distribution; example for Ubuntu / Debian / Mint):
  ```bash
  sudo apt update && sudo apt install -y \
    build-essential pkg-config ffmpeg \
    libfontconfig1-dev libxkbcommon-dev libwayland-dev libx11-dev
  ```
* **Rust crates** (managed automatically via `Cargo.toml`):
  * `slint` / `slint-build` (`1.9`) — native declarative UI compiled at build time (no WebView/Chromium).
  * `rfd` (`0.15`) — native file open/save dialogs.
  * `rayon` (`1.10`) — multi-threaded bicubic resizing for video export.
  * `image` (`0.25`, `jpeg` feature) — in-memory JPEG proxy encoding/decoding for the 30s preview.
  * `regex` (`1.11`) — FFmpeg `silencedetect` timestamp parsing.
  * `rustface` (`0.1.7`) — native frontal face detection.

### 3. Optional Face Lock Model (`rustface`)
To enable actual facial detection instead of the upper-center fallback `(0.5, 0.40)`, place `seeta_fd_frontal_v1.0.bin` in one of these paths:
* `models/seeta_fd_frontal_v1.0.bin` (project directory or next to the compiled executable)
* `seeta_fd_frontal_v1.0.bin` (project directory or next to the compiled executable)

---

## Quick Start (Linux Binary)

1. Download **`zoom-automatic`** from the **[Releases](../../releases)** page.
2. Grant execution permission:
   ```bash
   chmod +x zoom-automatic
   ```
3. Launch from your terminal or file manager:
   ```bash
   ./zoom-automatic
   ```
4. Pick your **Original Video** and **Save Location**, adjust **Style**, **Zoom**, and **Interval**, inspect the cuts in the **Preview** tab, and click **Export Full Video** (or toggle off full video to export just the 30s clip).

---

## Building from Source

1. Clone the repository and enter the directory:
   ```bash
   git clone [https://github.com/oudim/zoom-automatic.git](https://github.com/oudim/zoom-automatic.git)
   cd zoom-automatic
   ```

2. Compile the optimized release binary (`opt-level = 3`, thin LTO, stripped):
   ```bash
   cargo build --release
   ```

3. Run the application:
   ```bash
   ./target/release/zoom-automatic
   ```

---

## Project Structure

```text
zoom-automatic/
├── Cargo.toml               # Rust dependencies & release optimization profile
├── build.rs                 # Compile-time Slint UI builder
├── .gitignore               # Ignores /target/, models/*.bin & local test videos
├── LICENSE                  # MIT License
├── README.md                # English documentation
├── README.pt-BR.md          # Portuguese (Brazil) documentation
├── models/                  # Optional SeetaFace model (seeta_fd_frontal_v1.0.bin)
├── ui/
│   ├── components.slint     # macOS Dark theme palette & custom widgets
│   └── app.slint            # Main window layout (Configure & Preview tabs)
└── src/
    ├── main.rs              # Slint ↔ Rust bindings, native dialogs, timer & worker threads
    └── core/
        ├── mod.rs
        ├── analyzer.rs      # ffprobe metadata, FFmpeg silence detection & rustface anchor
        ├── zoom_engine.rs   # Keyframes, ease-in-out interpolation & crop geometry
        ├── image_ops.rs     # Bilinear resize, parallel Catmull-Rom bicubic & crop guide
        ├── preview_engine.rs# 30s in-memory JPEG proxy cache
        └── renderer.rs      # Single-pass FFmpeg -> Rust -> FFmpeg H.264 pipe
```

---

## License

Distributed under the **MIT License**. See [LICENSE](LICENSE) for details.
