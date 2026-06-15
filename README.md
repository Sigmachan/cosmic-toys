# cosmic-toys

A native **COSMIC** gaming control panel **+** software catalog, written in Rust on
[libcosmic](https://github.com/pop-os/libcosmic). Single window, no web stack, no
daemon, no telemetry — and zero runtime dependencies beyond the desktop itself.

It started as a convenient way to browse the [LinuxToys](https://github.com/psygreg/linuxtoys)
software recommendations, then grew a gaming dashboard that drives the rest of the
stack (HDR, GPU, gamescope, Proton).

![COSMIC](https://img.shields.io/badge/desktop-COSMIC-cba6f7) ![Rust](https://img.shields.io/badge/rust-libcosmic-fab387) ![license](https://img.shields.io/badge/license-MIT-a6e3a1)

## What it does

### ⚡ Ready to Play — gaming dashboard
The landing page. Tiles that *link to the tools that already own each job* rather
than re-implement them:

| Tile | Action |
|------|--------|
| **HDR / wide gamut** | opens `kms-hdr-panel` |
| **Shader cache** | purges GL / Vulkan / DXVK / Steam shader caches (with a terminal confirm) |
| **GPU — LACT** | launches `lact gui` |
| **Gamescope / Displays** | opens `cosmic-settings` (the Gaming page) |
| **MangoHud** | edits `~/.config/MangoHud/MangoHud.conf` |
| **Proton GE / EM** | opens `compatibilitytools.d` |

### 📦 Software catalog — 232 curated apps, 13 categories
- **One-click install** for 173 of them — `paru -S` for native packages,
  `flatpak install` for the rest. Every install opens a terminal, shows the exact
  command, and waits for your confirmation before running. Nothing happens silently.
- **Live `installed ✓` badges** — a single `pacman -Qq` + `flatpak list` scan marks
  what you already have; refreshes when you switch categories.
- **Per-category “★ Must-have” picks** — an opinionated top tier in each category,
  then the rest, so you can orient at a glance.
- **Live search** across the whole catalog.
- **Repo / copy** buttons on every card.

## Install

```sh
git clone https://github.com/Sigmachan/cosmic-toys
cd cosmic-toys
cargo build --release
install -Dm755 target/release/cosmic-toys ~/.local/bin/cosmic-toys
install -Dm644 ru.sigmachan.Toys.desktop ~/.local/share/applications/ru.sigmachan.Toys.desktop
```

Then launch **Toys** from the COSMIC launcher, or run `cosmic-toys`.

## Catalog data

The catalog is baked into the binary, generated from a checkout of
[`psygreg/scripts`](https://github.com/psygreg/scripts):

```sh
git clone --depth 1 https://github.com/psygreg/scripts /tmp/lt-scripts
python3 tools/gen_catalog.py /tmp/lt-scripts   # → src/catalog.rs
```

The generator fixes several defects in the upstream data on the way through:
drops non-app helper scripts, repairs broken `flatpak --skip-user` placeholders,
prefers a native Arch package over a flatpak when names match, de-duplicates
per-distro script variants, and marks a few apps repo-only where there is no clean
single install command.

## Stack

Rust · libcosmic (git) · iced 0.14 · wgpu. Built against a nightly toolchain.
Catppuccin theming comes from COSMIC automatically.

## License

MIT
