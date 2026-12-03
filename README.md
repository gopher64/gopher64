# Gopher64 for Wii U

A port of [gopher64](https://github.com/gopher64/gopher64), the highly compatible N64 emulator
written in Rust, to the Nintendo Wii U (Cafe OS, `powerpc-nintendo-cafe`).

This repository is a fork of **[gopher64/gopher64](https://github.com/gopher64/gopher64)**. All of the
emulation (CPU, RSP, FPU, memory map, cartridge and controller logic, savestates) is the original
project's code. The fork only adds what the console needs: a build for the Wii U, a platform layer,
a software renderer and a new menu. The upstream README is kept in
[docs/UPSTREAM_README.md](docs/UPSTREAM_README.md). Please report emulation bugs that also happen on
desktop to the upstream project.

> **Status: technical preview, not playable.** The core boots on the Wii U, the launcher works and
> the software RDP draws recognisable pictures on the desktop. On a real console the menu is slow
> and games run far below playable speed, with rendering glitches and at the N64's native low
> resolution. The emulator core runs as an interpreter on a CPU that is much slower than what it was
> written for, so reaching playable speed needs a different approach, not tuning (see [docs/PERFORMANCE_PLAN.md](docs/PERFORMANCE_PLAN.md)). See [Status](#status).

## Screens

| Main menu | Game list |
| --- | --- |
| ![Main menu](docs/screenshots/main-menu.jpg) | ![Game list](docs/screenshots/game-list.jpg) |
| **Settings** | **Pause menu** |
| ![Settings](docs/screenshots/settings.jpg) | ![Pause menu](docs/screenshots/pause-menu.jpg) |

These are rendered by the host tests from the same code the Wii U runs (`GUI_DUMP_DIR`), not photos of a console. The `ui-guidelines` review is in [docs/UI_REVIEW.md](docs/UI_REVIEW.md).

## Why a software renderer

Desktop gopher64 draws with `parallel-rdp`, which needs Vulkan. The Wii U GPU has no Vulkan, so this
port draws the N64 picture on the CPU (`src/softrdp`) and shows it through `OSScreen`. The CPU is a
1.24 GHz PowerPC without SIMD and the emulator is accuracy first (interpreted VR4300, low level RSP),
so this is demanding. Treat speed as an open question until it is measured on a console.

## Interface

The launcher follows the layout of console emulator front ends such as
[Snes9x GX](https://github.com/dborth/snes9xgx) (header, list, details, button hints) in a dark
green N64 theme.

| Screen | What it does |
| --- | --- |
| Main menu | Choose game, Settings, About, Exit |
| Choose game | Lists the ROMs on the SD card with the title and region read from the cartridge header |
| Settings | Screen size (fit 4:3, integer, stretch), frame rate badge, volume, overclock, Expansion Pak |
| In-game menu | Resume, reset, save and load state (10 slots), settings, quit to menu |

### Controls

| Button | Action |
| --- | --- |
| D-pad, left stick | Move in menus. In game: D-pad and analog stick |
| A / B | Accept / back in menus. In game: A and B |
| L / R | Page up / page down in menus. In game: L and R |
| ZL or ZR | Z trigger |
| Right stick, X, Y | C buttons |
| + | START |
| - | Open the in-game menu |

## Install

1. Install [Aroma](https://wiiu.hacks.guide/#/aroma/getting-started).
2. Copy `gopher64.wuhb` to `sd:/wiiu/apps/`.
3. Put your own ROMs (`.z64`, `.n64`, `.v64`, `.zip`, `.7z`) in `sd:/wiiu/apps/gopher64/roms/`.
4. Start Gopher64 from the Wii U menu.

No ROMs or BIOS files are included or distributed. Use games you own.

## Build

Everything runs in Docker, so you only need Docker.

```sh
wiiu/build.sh
```

The first run builds the Rust toolchain for the target (about 6 minutes, roughly 15 GB of disk).
After that a build takes about half a minute and writes `target/wiiu/gopher64.{elf,rpx,wuhb}`.

The toolchain is the `powerpc-nintendo-cafe` fork of rustc from
[rust-wiiu](https://github.com/rust-wiiu/rust), with two small build-time patches described in
[wiiu/toolchain/Dockerfile](wiiu/toolchain/Dockerfile).

To run the host tests (menu, ROM header parsing, settings, key repeat):

```sh
cargo test --lib
```

## Testing in Cemu

```sh
wiiu/cemu-run.sh target/wiiu/gopher64.rpx 60
```

Cemu 2.6's recompiler crashes on the atomic loops Rust generates (seen on macOS under Rosetta), so the
script uses Cemu's interpreter. It is accurate but slow: use it to check behavior, not speed.
`sd:/wiiu/apps/gopher64/test_input.txt` can script button presses (`<frame> <up|down|left|right|a|b|pause>`)
to drive the menu without a controller.

## Status

| Area | State |
| --- | --- |
| Core (CPU, FPU, RSP with scalar vector unit, memory, savestates) | Builds and boots on the Wii U target. CPU state matches the desktop build frame for frame (checked on Banjo-Kazooie with the `state-hash` feature, 50 frames) |
| Launcher, settings, pause menu | Working, tested on the host and in Cemu |
| Video | Software RDP renders the Banjo-Kazooie intro, title screen and gameplay and the Majora's Mask opening with textures and lighting (checked on the desktop at full speed). Not modelled yet: anti-aliasing coverage, dither, mip-map LOD, YUV, noise, key and fog accuracy. Other games are untested |
| Audio | Output through AX. Starts and runs in Cemu; sound quality not listened to yet |
| Controller | GamePad only |
| Netplay, RetroAchievements, USB, Game Boy cart | Not available on the Wii U |
| Speed on real hardware | Not measured |

## Drawing on a second core (experimental)

The software renderer can run on its own thread, which on the Wii U is a second core. It is off by default. Set `"rdp_thread": true` in `sd:/wiiu/apps/Gopher64/config/interface.json` to try it (create the file with just that line if it does not exist). On a desktop, with the same frames out (checked frame by frame on five games), it was about 9 percent faster. It has not been measured on a console, so it is not known whether it helps there. `perf.log` records whether it was on.

## Games seen so far

Looked at on the desktop test harness, not on a console. The software RDP is shared, so a console should draw the same pictures, only slower.

| Game | What was seen |
| --- | --- |
| Banjo-Kazooie (Europe) | Title screen, intro and gameplay look right |
| Banjo-Tooie (Europe, USA) | Title screen and gameplay look right, with a few thin lines on some surfaces |
| Jet Force Gemini (Europe) | Title screen and intro look right. The left and right edges are dark with vertical streaks, which looks like an effect of the game itself and has not been confirmed either way |
| Majora's Mask (Europe) | Opening scene looks right |
| Conker's Bad Fur Day (Europe) | The room and the file menu look right, but characters are drawn black: a texture that the game builds at run time comes out as garbage. Cause not found |
| Pokemon Stadium 2 (Europe) | Title screen and stadium look right, with short bursts of noise on some transitions |

All of them show a few frames of noise right after boot, before the game draws anything.

## How it is built

| Path | Content |
| --- | --- |
| `src/device`, `src/savestates.rs`, ... | The original emulator core |
| `src/compat/scalar.rs` | Pure Rust stand-in for the SSE intrinsics the RSP uses, for hosts without SIMD |
| `src/softrdp` | Software RDP and VI scanout |
| `src/cafe` | Wii U platform layer: `ui` replacement, display, GamePad, menu glue |
| `src/gui` | The launcher, OS independent, tested on the host |
| `wiiu/` | Docker toolchain and build and test scripts |

## Credits and licenses

- **gopher64** by Logan McNaughton and contributors, GPL-3.0: the emulator this is a port of.
- **rust-wiiu** ([rust-lang fork with std for Cafe OS](https://github.com/rust-wiiu/rust), `cafe-sys`, `cargo-wiiu`).
- **Snes9x GX** by [dborth](https://github.com/dborth) and contributors: inspiration for the front end layout. No code was taken from it.
- **Chakra Petch** font by The Chakra Petch Project Authors, SIL Open Font License ([assets/fonts/OFL.txt](assets/fonts/OFL.txt)).
- Cemu is used for testing.

This project is licensed under the GNU General Public License v3.0, like gopher64. See [LICENSE](LICENSE).
Nintendo 64 and Wii U are trademarks of Nintendo. This project is not affiliated with Nintendo.
