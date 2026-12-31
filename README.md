# doom-rs — GPU-Offloaded Cross-Platform Doom in Rust

A faithful, high-FPS, cross-platform **Doom** source port written in **Rust** (`wgpu`, `winit`, `gilrs`, `cpal`) built against the specification in [`GAME_SPEC.md`](GAME_SPEC.md).

It preserves classic **WAD/BSP** simulation semantics (16.16 fixed-point math, fixed `35 Hz` tic loop, exact 256-entry `RN_TABLE` RNG, deterministic `state_hash()`) while offloading rendering, palette/CRT shaders, and 3D rasterization to the GPU across **macOS (Metal)**, **Linux x86_64 & ARM64 / Raspberry Pi 4 & 5 (Vulkan / GLES)**, and **Windows (DX12 / Vulkan)**, with **USB & Bluetooth** controller support for **Xbox**, **PlayStation 5 (DualSense)**, **Switch Pro**, and **Generic HID** gamepads.

---

## Screenshots

All screenshots below are real `1280×720` GPU frames captured directly via `doom-rs --screenshot` on **Apple M5 (Metal)** using open-licensed **Freedoom v0.13.0** IWADs.

### Title Screen (`TITLEPIC` + Interactive Menu + Skill Select)
![Doom-rs Title Screen with Freedoom TITLEPIC and interactive menu](docs/screenshots/title_screen.png)

### Mode B — GPU Hardware 3D Rasterizer (Freedoom Phase 2 · `MAP01`)
![Mode B GPU 3D Rasterizer on Freedoom MAP01](docs/screenshots/mode_b_map01_gpu3d.png)

### Mode A — GPU Compute Palette LUT + Retro CRT Filter (Freedoom Phase 2 · `MAP01`)
![Mode A GPU Compute Palette and Retro CRT on Freedoom MAP01](docs/screenshots/mode_a_map01_crt.png)

### Freedoom Phase 1 (`E1M1`) — Panoramic Sky, Telemetry Overlay & Subtitles
![Mode B on Freedoom E1M1 with telemetry overlay and accessibility subtitles](docs/screenshots/mode_b_e1m1_action.png)

### Live Vector Automap, Telemetry & Dynamic PS5 DualSense Prompt Bar
![Live vector automap overlay with telemetry and PS5 DualSense button prompts](docs/screenshots/automap_hud.png)

### Autonomous Playthrough Agent Verification (`--agent-play`)
The built-in AI verification bot plays through the real engine pipeline (`TITLEPIC` → Skill Select → Spawn Ghost Check → Combat → Navigation → Pickups → Automap → Mode A CRT) and writes keyframe captures to `docs/agent_verify/`:

| Verification Shot | What It Proves |
| :--- | :--- |
| ![Spawn check with zero ghost](docs/agent_verify/02_spawn_no_ghost.png) | Turning 180° back toward `MAP01` Player 1 start confirms **0 ghost player sprites**. |
| ![Agent combat engagement](docs/agent_verify/03_agent_combat.png) | Live combat, enemy alerting, LOS targeting, and pistol firing (`4` enemies killed). |
| ![Agent automap after run](docs/agent_verify/06_agent_automap.png) | `2786.8` units traveled, `4/18` kills, `4/57` items, bruised face (`60%` HP, `4%` armor), `445.5 FPS`. |

---

## Key Features

- **Decoupled 35 Hz Deterministic Simulation (`doom_sim`):** Zero GPU/windowing/audio dependencies. Implements 16.16 `Fixed32`, `Bam` binary angles, exact vanilla `RN_TABLE` RNG, BSP traversal/LOS, wall-sliding collision (`24` unit step-up / `56` headroom), doors/lifts/switches/teleporters/exits, hitscan & projectile weapons, barrel chain-explosions, monster AI, pickups, damaging floors, secrets, versioned JSON save/load (`DOOMRS_SAVE` v1), and deterministic FNV-1a `state_hash()`.
- **Dual-Mode GPU Offloading (`gpu_renderer` via `wgpu 24`):**
  - **Mode A — GPU-Accelerated Software/Palette Pipeline (Purist):** Runs a headless BSP column/span software rasterizer into an `R8Uint` indexed framebuffer (`320×200` or `640×400`), then dispatches a WGSL **compute shader** (`palette_compute.wgsl`) for `PLAYPAL` LUT expansion, linear gamma conversion, and tinting, followed by an aspect-correcting present shader supporting `Nearest`, `Sharp Bilinear`, and `Retro CRT` (curvature, scanlines, RGB shadow mask, vignette).
  - **Mode B — GPU Hardware 3D Rasterizer / Hybrid (Modern):** Packs map wall textures, flats, and sprites into GPU atlases (`≤ 4096×4096`, safe for Raspberry Pi VideoCore limits), triangulates sectors with `earcutr`, updates dynamic doors/lifts/lights in-place via `queue.write_buffer`, and renders panoramic sky, depth-tested billboard sprites, distance-diminishing Doom lighting, fake N/S vs E/W wall contrast, and GPU 2D `STBAR`/weapon/automap/HUD overlays.
- **Native Open-Licensed Assets (`wad_loader`):** Full IWAD/PWAD override reader supporting `freedoom1.wad`, `freedoom2.wad`, and user-supplied commercial Doom IWADs; DeePsea tall-patch support; `PLAYPAL`/`COLORMAP`; `TEXTURE1`/`TEXTURE2`; `F_*` flats; `S_*` sprites with mirror flags; `DS*` DMX SFX; `GENMIDI`; and **both `MUS\x1a` and Standard MIDI (`MThd`)** music lumps.
- **Zero-SoundFont Audio Engine (`audio_engine`):** Cross-platform `cpal` audio mixer with 16 spatial stereo DMX SFX voices and a pure-Rust 140 Hz `MUS`/SMF-to-`MUS` 2-operator FM synthesizer driven by the WAD's own `GENMIDI` lump.
- **USB & Bluetooth Gamepad Support (`input_layer`):** Powered by `gilrs 0.11` (`evdev` on Linux/Raspberry Pi, `wgi` + `xinput` on Windows, `IOKit` on macOS) with hot-plug/disconnect recovery, dual-stick FPS controls, radial deadzones, power sensitivity curves, analog trigger thresholds, dynamic button prompt glyphs, and persistent TOML configuration.
- **Accessibility & Comfort:** Configurable FOV (`freelook`), head-bob toggle, screen-shake scale, damage/pickup flash intensity, and live audio subtitles (`[F6]`).

---

## Measured Benchmarks (Apple M5 · Metal)

Captured via the built-in deterministic `--benchmark 350` harness (`1280×720` output, `640×400` internal Mode A buffer, full GPU frame readback included):

| Mode | GPU Adapter | Resolution | Effective Sim TPS | Render FPS | Avg Frame | p99 Frame | Deterministic State Hash |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| **Mode B (GPU 3D)** | Apple M5 (`Metal`, High) | `1280×720` | `523.6 TPS` | **538.4 FPS** | `1.86 ms` | `3.52 ms` | `85AB00D306A1EC70` |
| **Mode A (GPU Palette + CRT)** | Apple M5 (`Metal`, High) | `1280×720` (`640×400` int.) | `421.7 TPS` | **429.6 FPS** | `2.33 ms` | `3.64 ms` | `85AB00D306A1EC70` |

Both modes produce the **exact same deterministic simulation hash** (`85AB00D306A1EC70`).

### Raspberry Pi 4 / 5 Guardrails
`AdapterProfile::classify` automatically detects VideoCore / V3D / Broadcom / software adapters as `GpuTier::Low`, capping texture atlas dimensions within `device.limits().max_texture_dimension_2d` (max `4096`), defaulting Mode A internal resolution to `320×200`, and disabling heavy bloom effects.

---

## Workspace Architecture

| Crate | Responsibility | Key Modules |
| :--- | :--- | :--- |
| [`crates/wad_loader`](crates/wad_loader) | Bounds-checked IWAD/PWAD reader & asset decoders | `wad`, `palette`, `graphics`, `map`, `audio_lumps` |
| [`crates/doom_sim`](crates/doom_sim) | Headless deterministic 35 Hz simulation & software rasterizer | `fixed`, `rng`, `input`, `defs`, `bsp`, `world`, `soft_render`, `save` |
| [`crates/gpu_renderer`](crates/gpu_renderer) | Dual-mode `wgpu` GPU renderer, texture atlases & WGSL shaders | `adapter`, `atlas`, `geometry`, `shaders/*.wgsl`, `lib` |
| [`crates/audio_engine`](crates/audio_engine) | Spatial DMX SFX mixer + `GENMIDI` FM synth (`MUS` & SMF) | `sfx`, `mus`, `lib` |
| [`crates/input_layer`](crates/input_layer) | Keyboard/mouse, USB/BT gamepads & TOML config persistence | `config`, `gamepad`, `lib` |
| [`crates/doom_app`](crates/doom_app) | `doom-rs` CLI, `winit 0.30` loop, `--benchmark` & `--screenshot` | `main` |

---

## Quick Start

### 1. Fetch Open-Licensed Freedoom IWADs (v0.13.0)
Proprietary id Software IWADs are **not** bundled. Fetch and SHA-256 verify `freedoom1.wad` and `freedoom2.wad`:

```bash
# macOS / Linux / Raspberry Pi OS
./scripts/fetch_freedoom.sh
```

```powershell
# Windows (PowerShell)
.\scripts\fetch_freedoom.ps1
```

### 2. Build & Run

```bash
# Release build and launch Freedoom Phase 2 (MAP01, Mode B GPU 3D)
cargo run --release --bin doom-rs

# Launch Freedoom Phase 1 (E1M1)
cargo run --release --bin doom-rs -- --iwad assets/freedoom/freedoom1.wad --warp E1M1

# Launch purist Mode A (GPU Compute Palette + Retro CRT)
cargo run --release --bin doom-rs -- --renderer mode-a --filter crt --res 640x400

# Run with your own commercial Doom / Doom II IWAD and PWAD override
cargo run --release --bin doom-rs -- -iwad /path/to/DOOM2.WAD -file mymod.wad -warp 1 -skill 4
```

### 3. Run Tests & Benchmarks

```bash
# Run unit, WAD-parsing, determinism, ghost-free spawn, audio & headless GPU smoke tests (12 tests)
cargo test --workspace

# Run autonomous gameplay & graphics verification agent
./target/release/doom-rs --agent-play docs/agent_verify --width 1280 --height 720

# Run deterministic GPU benchmarks
./target/release/doom-rs --benchmark 350 --renderer mode-b
./target/release/doom-rs --benchmark 350 --renderer mode-a --filter crt --res 640x400
```

---

## Cross-Platform Build Matrix

| Platform | Arch | `wgpu` Backend | System Dependencies |
| :--- | :--- | :--- | :--- |
| **macOS** | `aarch64` (Apple Silicon), `x86_64` | Metal | Xcode Command Line Tools (`xcode-select --install`) |
| **Linux** | `x86_64`, `aarch64` | Vulkan (GL fallback) | `libasound2-dev libudev-dev libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libvulkan-dev mesa-vulkan-drivers pkg-config` |
| **Raspberry Pi OS** | `aarch64` (Pi 4 / Pi 5) | Vulkan (`v3dv`) / GLES | Same as Linux + up-to-date Mesa (`mesa-vulkan-drivers`) |
| **Windows** | `x86_64` | DX12 / Vulkan | MSVC Build Tools (`wgi` + `xinput` enabled automatically in `input_layer`) |

CI cross-build checks are defined in [`.github/workflows/ci.yml`](.github/workflows/ci.yml), including an `aarch64-unknown-linux-gnu` Raspberry Pi cross-check job.

---

## Controls & USB / Bluetooth Gamepads

| Action | PS5 DualSense | Xbox One / Series X\|S | Switch Pro / Generic HID | Keyboard + Mouse |
| :--- | :--- | :--- | :--- | :--- |
| **Move / Strafe** | Left Stick / D-Pad | Left Stick / D-Pad | Left Stick / D-Pad | `W` `A` `S` `D` / `↑` `↓` |
| **Turn / Freelook** | Right Stick | Right Stick | Right Stick | Mouse / `←` `→` |
| **Fire Weapon** | `R2` (or `Square`) | `RT` (or `X`) | `ZR` / `R2` (or `West`) | Left Click / `Space` / `Ctrl` |
| **Use (Doors/Switches)** | `Cross` | `A` | `B` / `South` | `E` |
| **Run Modifier** | `L2` / `L3` | `LT` / `L3` | `ZL` / `L3` | `Shift` (always-run toggle in config) |
| **Cycle Weapon** | `L1` / `R1` | `LB` / `RB` | `L` / `R` | Mouse Wheel / `1`–`7` |
| **Automap** | `Create` / `Touchpad` | `View` | `-` / `Select` | `Tab` |
| **Pause Menu** | `Options` | `Menu` | `+` / `Start` | `Esc` |

### Linux & Raspberry Pi Controller Setup
- **Permissions (`evdev`):** Add your user to the `input` group so USB and Bluetooth controllers can be read directly without root:
  ```bash
  sudo usermod -aG input "$USER"
  # log out and back in
  ```
- **Bluetooth Pairing:** Pair DualSense or Xbox controllers via `bluetoothctl` / BlueZ; `doom-rs` handles hot-plugging and reconnects cleanly without stalling the 35 Hz simulation loop.

### Engine & Title Screen Hotkeys
- **Title Screen:** Launches on `TITLEPIC` with `M_DOOM` logo, animated skull cursor, `D_DM2TTL`/`D_INTRO` music, `NEW GAME` → Skill Select (`1`–`5`), `LOAD GAME`, `OPTIONS` (toggle Mode B / Mode A), and `QUIT GAME`. Pass `--warp <MAP>` to jump straight into a level.
- `[F2]` Toggle Renderer (`Mode B GPU 3D` ↔ `Mode A GPU Palette`)
- `[F3]` Cycle Mode A Present Filter (`Nearest` → `Sharp Bilinear` → `Retro CRT`)
- `[F4]` Toggle Telemetry & GPU Stats Overlay
- `[F5]` Quick Save · `[F9]` Quick Load
- `[F6]` Toggle Accessibility Audio Subtitles
- `[F7]` Toggle Freelook Pitch
- `[Tab]` Toggle Vector Automap · `[Esc]` Pause / Release Mouse
- `[N]` Noclip · `[G]` God Mode · `[R]` Restart Map (when dead)

---

## CLI Options & Configuration

```text
--iwad, -i <PATH>         Path to IWAD (auto-discovers assets/freedoom/freedoom2.wad)
--file, -f <PWAD>...      Optional PWAD override(s)
--warp, -w <MAP>          Jump to map (e.g. MAP01, 1, E1M1)
--skill, -s <1..5>        Skill level (default: 3)
--renderer <mode-a|mode-b> Select GPU offloading mode
--filter <nearest|bilinear|crt> Select Mode A upscale filter
--res <320x200|640x400>   Mode A internal framebuffer resolution
--width / --height        Window or screenshot dimensions (default: 1280x720)
--freelook                Enable vertical mouse/stick pitch
--no-audio                Run without opening an audio device
--automap / --telemetry / --subtitles
--benchmark, --timedemo <TICS>  Run headless GPU benchmark and print metrics
--screenshot <PNG_PATH>   Capture headless GPU screenshot and exit
--title-screen            Render the Title Screen menu for `--screenshot`
--agent-play <OUT_DIR>    Run autonomous gameplay & graphics verification agent
```

Persistent settings are stored in TOML at `~/.config/doom-rs/config.toml` (or your platform's `dirs::config_dir()` equivalent), including video mode, FOV, audio volumes, deadzones, sensitivity curves, trigger thresholds, rumble preference, head-bob, screen-shake, flash intensity, and subtitles.

---

## Licensing & Pinned Upstream References

- **Source Code:** Distributed under **GPL-2.0-or-later** ([`LICENSE`](LICENSE)), respecting `id-software/DOOM` engine reference semantics.
- **Pinned References** (documented in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)):
  - `id-software/DOOM`: commit `a77dfb96cb91780ca334d0d4cfd86957558007e0` (GPL-2.0)
  - `freedoom/freedoom`: release `v0.13.0`, commit `cfb8644b1a8dc7d7d2177e6a892ccaa2922bdaae` (BSD-3-Clause; see `assets/freedoom/COPYING.txt` after running `fetch_freedoom`)
