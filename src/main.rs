// Loadout — a cross-desktop gaming control panel + LinuxToys software catalog.
// Author: Kira & Ethan

mod catalog;
use catalog::{App as Pkg, CATALOG};

use cosmic::app::Settings;
use cosmic::iced::{Alignment, Length, Size};
use cosmic::prelude::*;
use cosmic::widget::nav_bar;
use cosmic::{executor, widget, Core};
use std::collections::HashSet;
use std::process::{Command, Stdio};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let settings = Settings::default()
        .size(Size::new(1180.0, 820.0))
        .size_limits(
            cosmic::iced::Limits::NONE
                .min_width(640.0)
                .min_height(480.0),
        );
    cosmic::app::run::<App>(settings, ())?;
    Ok(())
}

/// Sentinel nav ids (vs. a real catalog category index).
const DASH: usize = usize::MAX;
const OPT: usize = usize::MAX - 1;

/// Recommended Proton launch string for an NVIDIA + Wayland rig: Reflex/NVAPI
/// (the real latency lever), keep shader cache, gamemode CPU scoping, MangoHud.
const LAUNCH_BASE: &str =
    "PROTON_ENABLE_NVAPI=1 DXVK_ENABLE_NVAPI=1 __GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1 gamemoderun mangohud %command%";

const SHADER_PURGE: &str = "rm -rf ~/.cache/mesa_shader_cache ~/.cache/mesa_shader_cache_db \
~/.nv/GLCache ~/.cache/nvidia/GLCache ~/.cache/*.dxvk-cache 2>/dev/null; \
find ~/.local/share/Steam/steamapps/shadercache -mindepth 1 -maxdepth 1 -exec rm -rf {} + 2>/dev/null; \
echo 'GL / Vulkan / DXVK shader caches cleared'";
const MANGOHUD_EDIT: &str =
    "mkdir -p ~/.config/MangoHud && ${EDITOR:-nano} ~/.config/MangoHud/MangoHud.conf";
const PROTON_DIR: &str =
    "mkdir -p ~/.local/share/Steam/compatibilitytools.d && xdg-open ~/.local/share/Steam/compatibilitytools.d";

/// Installed-package state, gathered once with two cheap queries.
#[derive(Clone, Debug, Default)]
pub struct Installed {
    pacman: HashSet<String>,
    flatpak: HashSet<String>,
    ready: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Unknown,
    Installed,
    Missing,
}

/// Desktop environment, for routing settings/HDR actions to the native tool.
#[derive(Clone, Copy, PartialEq)]
enum De {
    Cosmic,
    Kde,
    Gnome,
    Other,
}

fn detect_de() -> De {
    let d = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_uppercase();
    if d.contains("COSMIC") {
        De::Cosmic
    } else if d.contains("KDE") || d.contains("PLASMA") {
        De::Kde
    } else if d.contains("GNOME") {
        De::Gnome
    } else {
        De::Other
    }
}

/// Is `bin` on PATH? (No subprocess — just a filesystem check.)
fn has(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(bin).is_file()))
        .unwrap_or(false)
}

/// Open the native settings app for this desktop.
fn settings_cmd(de: De) -> &'static str {
    match de {
        De::Cosmic => "cosmic-settings",
        De::Kde => "systemsettings",
        De::Gnome => "gnome-control-center",
        De::Other => "xdg-open settings:",
    }
}

/// Open native HDR / display controls.
fn hdr_cmd(de: De) -> &'static str {
    match de {
        // Kira's own injector panel on COSMIC; native display KCM/panel elsewhere.
        De::Cosmic if has("kms-hdr-panel") => "kms-hdr-panel",
        De::Cosmic => "cosmic-settings",
        De::Kde => "systemsettings kcm_kscreen",
        De::Gnome => "gnome-control-center display",
        De::Other => "xdg-open settings:",
    }
}

/// Read-once system tuning state, for the Optimization panel.
#[derive(Clone, Debug, Default)]
pub struct SysInfo {
    /// Path to the AMD 3D V-Cache mode node, if this is an X3D chip.
    x3d_node: Option<String>,
    x3d_mode: String,
    /// CPUs on the V-cache die (largest L3), comma-joined for `taskset -c`.
    x3d_mask: Option<String>,
    governor: String,
    split_lock: String,
    max_map_count: String,
    swappiness: String,
    ntsync: bool,
}

fn read_trim(path: &str) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Probe sysfs/proc once (instant file reads, no subprocess).
fn probe_sys() -> SysInfo {
    let x3d_node = [
        "/sys/devices/platform/AMDI0101:00/amd_x3d_mode",
        "/sys/bus/platform/drivers/amd_x3d_vcache/AMDI0101:00/amd_x3d_mode",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).exists())
    .map(String::from);
    let x3d_mode = x3d_node.as_deref().and_then(read_trim).unwrap_or_default();

    // V-cache die = the CPUs reporting the largest L3 (index3) size.
    let mut by_l3: std::collections::BTreeMap<u64, Vec<usize>> = std::collections::BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir("/sys/devices/system/cpu") {
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if let Some(n) = name
                .strip_prefix("cpu")
                .and_then(|n| n.parse::<usize>().ok())
            {
                let p = format!("/sys/devices/system/cpu/cpu{n}/cache/index3/size");
                if let Some(sz) = read_trim(&p) {
                    let kb: u64 = sz
                        .trim_end_matches(['K', 'M', 'G', 'B'])
                        .parse()
                        .unwrap_or(0)
                        * if sz.ends_with('M') {
                            1024
                        } else if sz.ends_with('G') {
                            1024 * 1024
                        } else {
                            1
                        };
                    by_l3.entry(kb).or_default().push(n);
                }
            }
        }
    }
    // Only a meaningful mask on an asymmetric-cache chip (>1 distinct L3 size).
    let x3d_mask = if by_l3.len() > 1 {
        by_l3.values().next_back().map(|cpus| {
            let mut c = cpus.clone();
            c.sort_unstable();
            c.iter().map(usize::to_string).collect::<Vec<_>>().join(",")
        })
    } else {
        None
    };

    SysInfo {
        x3d_node,
        x3d_mode,
        x3d_mask,
        governor: read_trim("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
            .unwrap_or_else(|| "?".into()),
        split_lock: read_trim("/proc/sys/kernel/split_lock_mitigate").unwrap_or_else(|| "?".into()),
        max_map_count: read_trim("/proc/sys/vm/max_map_count").unwrap_or_else(|| "?".into()),
        swappiness: read_trim("/proc/sys/vm/swappiness").unwrap_or_else(|| "?".into()),
        ntsync: std::path::Path::new("/dev/ntsync").exists(),
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    Search(String),
    Open(String),
    Copy(String),
    /// Run in a terminal with a confirm prompt (install / destructive actions).
    Install(String),
    /// Launch a GUI tool detached via `sh -c`.
    Launch(String),
    /// Result of the installed-package scan.
    Scanned(Installed),
    /// Re-run the installed-package scan (after an install).
    Rescan,
}

pub struct App {
    core: Core,
    nav_model: nav_bar::Model,
    query: String,
    installed: Installed,
    de: De,
    /// LinuxToys present → installs run through its multi-distro engine.
    lt: bool,
    sys: SysInfo,
}

impl App {
    fn active_cat(&self) -> usize {
        self.nav_model
            .active_data::<usize>()
            .copied()
            .unwrap_or(DASH)
    }

    /// The install command for an entry: prefer LinuxToys' cross-distro engine
    /// when present (handles every distro + its own tweaks/drivers/repos),
    /// else fall back to the baked native/flatpak command.
    fn install_cmd(&self, pkg: &Pkg) -> Option<String> {
        if self.lt && !pkg.script.is_empty() {
            Some(format!("linuxtoys --install --script {} -y", pkg.script))
        } else if !pkg.install.is_empty() {
            Some(pkg.install.to_string())
        } else {
            None
        }
    }

    /// Installed status for one catalog entry, derived from its install command.
    fn status_of(&self, pkg: &Pkg) -> Status {
        if !self.installed.ready || pkg.install.is_empty() {
            return Status::Unknown;
        }
        if let Some(rest) = pkg.install.strip_prefix("paru -S --needed ") {
            match rest.split_whitespace().next() {
                Some(p) if self.installed.pacman.contains(p) => Status::Installed,
                _ => Status::Missing,
            }
        } else if let Some(rest) = pkg.install.strip_prefix("flatpak install -y flathub ") {
            match rest.split_whitespace().last() {
                Some(id) if self.installed.flatpak.contains(id) => Status::Installed,
                _ => Status::Missing,
            }
        } else {
            Status::Unknown
        }
    }
}

fn scan_task() -> cosmic::app::Task<Message> {
    cosmic::task::future(async { Message::Scanned(collect_installed().await) })
}

/// Two cheap queries (`pacman -Qq`, `flatpak list`) → installed sets.
async fn collect_installed() -> Installed {
    let pacman = tokio::process::Command::new("pacman")
        .arg("-Qq")
        .output()
        .await
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let flatpak = tokio::process::Command::new("flatpak")
        .args(["list", "--app", "--columns=application"])
        .output()
        .await
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Installed {
        pacman,
        flatpak,
        ready: true,
    }
}

impl cosmic::Application for App {
    type Executor = executor::Default;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = "ru.sigmachan.Loadout";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, _flags: ()) -> (Self, cosmic::app::Task<Self::Message>) {
        let mut nav_model = nav_bar::Model::default();
        nav_model
            .insert()
            .text("⚡ Готово к игре")
            .icon(widget::icon::from_name("applications-games-symbolic"))
            .data::<usize>(DASH);
        nav_model
            .insert()
            .text("🛠 Оптимизация")
            .icon(widget::icon::from_name("preferences-system-symbolic"))
            .data::<usize>(OPT);
        for (i, cat) in CATALOG.iter().enumerate() {
            nav_model
                .insert()
                .text(format!("{}  ·  {}", cat.title, cat.items.len()))
                .icon(widget::icon::from_name(cat_icon(cat.id)))
                .data::<usize>(i);
        }
        nav_model.activate_position(0);

        let mut app = App {
            core,
            nav_model,
            query: String::new(),
            installed: Installed::default(),
            de: detect_de(),
            lt: has("linuxtoys"),
            sys: probe_sys(),
        };
        app.set_header_title("Loadout — gaming & software catalog".into());
        let cmd = app.update_title();
        (app, cosmic::app::Task::batch(vec![cmd, scan_task()]))
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        Some(&self.nav_model)
    }

    fn on_nav_select(&mut self, id: nav_bar::Id) -> cosmic::app::Task<Self::Message> {
        self.nav_model.activate(id);
        // Refresh installed badges on every category switch (two cheap queries).
        cosmic::app::Task::batch(vec![self.update_title(), scan_task()])
    }

    fn update(&mut self, message: Self::Message) -> cosmic::app::Task<Self::Message> {
        match message {
            Message::Search(q) => self.query = q,
            Message::Open(url) => spawn("xdg-open", &[&url]),
            Message::Copy(url) => {
                return cosmic::iced::clipboard::write::<cosmic::Action<Message>>(url);
            }
            Message::Install(cmd) => run_in_terminal(&cmd),
            Message::Launch(cmd) => launch_detached(&cmd),
            Message::Scanned(installed) => self.installed = installed,
            Message::Rescan => return scan_task(),
        }
        cosmic::app::Task::none()
    }

    fn view(&self) -> Element<'_, Self::Message> {
        let s = cosmic::theme::spacing();
        let active = self.active_cat();
        let q = self.query.trim().to_lowercase();
        let searching = !q.is_empty();

        let search = widget::text_input::search_input(
            "фильтр… (steam, vpn, nvidia, neovim, obs …)",
            &self.query,
        )
        .on_input(Message::Search)
        .on_clear(Message::Search(String::new()))
        .width(Length::Fill);

        let (heading, body): (String, Element<Self::Message>) = if searching {
            // Flat results across the whole catalog.
            let mut cards: Vec<Element<Self::Message>> = Vec::new();
            for cat in CATALOG {
                for pkg in cat.items {
                    let hay = format!("{} {} {}", pkg.name, pkg.host, cat.title).to_lowercase();
                    if hay.contains(&q) {
                        cards.push(card(pkg, self.status_of(pkg), self.install_cmd(pkg)));
                    }
                }
            }
            let heading = format!("Поиск «{}» — {} совпадений", self.query.trim(), cards.len());
            let body = if cards.is_empty() {
                Element::from(
                    widget::container(widget::text::body("Ничего не найдено по этому фильтру."))
                        .padding(s.space_l),
                )
            } else {
                scroll_grid(cards)
            };
            (heading, body)
        } else if active == DASH {
            ("⚡ Готово к игре".to_string(), dashboard(self.de))
        } else if active == OPT {
            ("🛠 Оптимизация".to_string(), optimization(&self.sys))
        } else {
            let cat = &CATALOG[active];
            let picks = essentials(cat.id);

            // Must-have picks (curated order), then the rest (alphabetical).
            let mut ess: Vec<Element<Self::Message>> = Vec::new();
            for name in picks {
                if let Some(pkg) = cat.items.iter().find(|p| p.name == *name) {
                    ess.push(card(pkg, self.status_of(pkg), self.install_cmd(pkg)));
                }
            }
            let rest: Vec<Element<Self::Message>> = cat
                .items
                .iter()
                .filter(|p| !picks.contains(&p.name))
                .map(|p| card(p, self.status_of(p), self.install_cmd(p)))
                .collect();

            let installed = cat
                .items
                .iter()
                .filter(|p| self.status_of(p) == Status::Installed)
                .count();
            let heading = format!(
                "{} — {} пунктов · {} установлено",
                cat.title,
                cat.items.len(),
                installed
            );

            let mut col = widget::Column::with_capacity(4).spacing(s.space_s);
            if !ess.is_empty() {
                col = col
                    .push(widget::text::heading("★ Маст-хэв"))
                    .push(grid(ess))
                    .push(widget::text::heading("Остальное"));
            }
            col = col.push(grid(rest));
            let body = Element::from(
                widget::scrollable(widget::container(col).padding([0, 0, s.space_l, 0]))
                    .width(Length::Fill)
                    .height(Length::Fill),
            );
            (heading, body)
        };

        widget::Column::with_capacity(3)
            .spacing(s.space_s)
            .padding(s.space_m)
            .push(search)
            .push(widget::text::title3(heading))
            .push(body)
            .into()
    }
}

impl App {
    fn update_title(&mut self) -> cosmic::app::Task<Message> {
        let active = self.active_cat();
        let cat = if active == DASH {
            "Готово к игре"
        } else if active == OPT {
            "Оптимизация"
        } else {
            CATALOG[active].title
        };
        let window_title = format!("{cat} — Loadout");
        self.set_header_title(format!("Loadout  ·  {cat}"));
        if let Some(id) = self.core.main_window_id() {
            self.set_window_title(window_title, id)
        } else {
            cosmic::app::Task::none()
        }
    }
}

/// Optimization panel — only the real, non-redundant levers for this rig
/// (the rest is already tuned by CachyOS/the kernel, shown read-only).
fn optimization(sys: &SysInfo) -> Element<'static, Message> {
    let s = cosmic::theme::spacing();
    let card = |title: String, desc: String, buttons: Vec<Element<'static, Message>>| {
        let mut row = widget::Row::with_capacity(buttons.len()).spacing(s.space_xs);
        for b in buttons {
            row = row.push(b);
        }
        widget::container(
            widget::Column::with_capacity(3)
                .spacing(s.space_xs)
                .push(widget::text::body(title))
                .push(widget::text::caption(desc))
                .push(row),
        )
        .class(cosmic::theme::Container::Card)
        .padding(s.space_s)
        .width(Length::Fixed(320.0))
        .into()
    };

    let mut cards: Vec<Element<'static, Message>> = Vec::new();

    // X3D V-Cache mode — the standout rig-specific lever (3D V-cache CPUs).
    if let Some(node) = &sys.x3d_node {
        let cache = format!("echo cache | sudo tee {node}");
        let freq = format!("echo frequency | sudo tee {node}");
        cards.push(card(
            "X3D V-Cache режим".into(),
            format!(
                "Приоритет 3D-кэш-CCD (игры) vs частотного (работа). Сейчас: {}.",
                if sys.x3d_mode.is_empty() {
                    "?"
                } else {
                    &sys.x3d_mode
                }
            ),
            vec![
                widget::button::suggested("Кэш (игры)")
                    .on_press(Message::Install(cache))
                    .into(),
                widget::button::standard("Частота (работа)")
                    .on_press(Message::Install(freq))
                    .into(),
            ],
        ));
    }

    // Per-game launch string — Reflex/NVAPI is the real NVIDIA latency lever.
    cards.push(card(
        "Лаунч-строка: Reflex + NVAPI".into(),
        "Steam → свойства игры → параметры запуска. Включает Reflex/NVAPI, кэш шейдеров, gamemode (CPU), MangoHud.".into(),
        vec![widget::button::suggested("Копировать")
            .on_press(Message::Copy(LAUNCH_BASE.into()))
            .into()],
    ));

    // CCD-pinned variant (only on an asymmetric-cache chip).
    if let Some(mask) = &sys.x3d_mask {
        let pinned = format!("taskset -c {mask} {LAUNCH_BASE}");
        cards.push(card(
            "Лаунч-строка + пин на X3D".into(),
            format!("То же + привязка к кэш-CCD по детекту L3. Ядра: {mask}."),
            vec![widget::button::suggested("Копировать")
                .on_press(Message::Copy(pinned))
                .into()],
        ));
    }

    // Read-only status — honest "already tuned" panel, no placebo buttons.
    let ok = |b: bool| if b { "✓" } else { "·" };
    let split_ok = sys.split_lock == "0";
    let mmc_ok = sys
        .max_map_count
        .parse::<u64>()
        .map(|v| v >= 1_000_000)
        .unwrap_or(false);
    let status = widget::Column::with_capacity(7)
        .spacing(s.space_xxs)
        .push(widget::text::body("Уже оптимально (ядро / CachyOS)"))
        .push(widget::text::caption(format!(
            "CPU governor: {}",
            sys.governor
        )))
        .push(
            widget::text::caption(format!(
                "{} split-lock mitigate: {} (0 = off)",
                ok(split_ok),
                sys.split_lock
            ))
            .class(if split_ok {
                cosmic::theme::Text::Accent
            } else {
                cosmic::theme::Text::Default
            }),
        )
        .push(
            widget::text::caption(format!(
                "{} vm.max_map_count: {}",
                ok(mmc_ok),
                sys.max_map_count
            ))
            .class(if mmc_ok {
                cosmic::theme::Text::Accent
            } else {
                cosmic::theme::Text::Default
            }),
        )
        .push(widget::text::caption(format!(
            "vm.swappiness: {}",
            sys.swappiness
        )))
        .push(
            widget::text::caption(format!("{} NTSYNC (futex/wine): present", ok(sys.ntsync)))
                .class(if sys.ntsync {
                    cosmic::theme::Text::Accent
                } else {
                    cosmic::theme::Text::Default
                }),
        );
    cards.push(
        widget::container(status)
            .class(cosmic::theme::Container::Card)
            .padding(s.space_s)
            .width(Length::Fixed(320.0))
            .into(),
    );

    let grid_el = widget::flex_row(cards)
        .align_items(Alignment::Start)
        .justify_items(Alignment::Start);
    Element::from(
        widget::scrollable(widget::container(grid_el).padding([0, 0, s.space_l, 0]))
            .width(Length::Fill)
            .height(Length::Fill),
    )
}

/// A wrapping grid of cards.
fn grid(cards: Vec<Element<'static, Message>>) -> Element<'static, Message> {
    widget::flex_row(cards)
        .align_items(Alignment::Start)
        .justify_items(Alignment::Start)
        .into()
}

/// A single scrollable grid (used for flat search results).
fn scroll_grid(cards: Vec<Element<'static, Message>>) -> Element<'static, Message> {
    let s = cosmic::theme::spacing();
    Element::from(
        widget::scrollable(widget::container(grid(cards)).padding([0, 0, s.space_l, 0]))
            .width(Length::Fill)
            .height(Length::Fill),
    )
}

/// Symbolic icon name for a category's nav entry.
fn cat_icon(id: &str) -> &'static str {
    match id {
        "game" => "applications-games-symbolic",
        "utils/privacy" => "network-vpn-symbolic",
        "devs" => "applications-engineering-symbolic",
        "devs/ides" => "text-editor-symbolic",
        "utils" => "applications-utilities-symbolic",
        "office" => "applications-graphics-symbolic",
        "chat" => "user-available-symbolic",
        "drivers" => "preferences-desktop-display-symbolic",
        "extra" => "preferences-system-symbolic",
        "repos" => "system-software-install-symbolic",
        "sysadm" => "utilities-terminal-symbolic",
        "utils/peripherals" => "input-mouse-symbolic",
        "edu" => "accessories-dictionary-symbolic",
        _ => "package-x-generic-symbolic",
    }
}

/// Curated must-have picks per category (Ethan's opinion, ordered). Names must
/// match catalog entries exactly; misses are skipped silently.
fn essentials(cat_id: &str) -> &'static [&'static str] {
    match cat_id {
        "game" => &[
            "Steam",
            "Heroic Games Launcher",
            "Lutris",
            "ProtonPlus",
            "Gamescope",
            "Gamemode",
            "GOverlay",
            "GPU Screen Recorder",
            "Lossless Scaling",
            "Protontricks",
            "Sunshine",
            "Moonlight",
        ],
        "utils/privacy" => &[
            "Hiddify",
            "WireGuard",
            "Mullvad VPN",
            "Proton VPN",
            "KeePassXC",
            "Bitwarden",
            "Cryptomator",
            "Mullvad Browser",
            "LibreWolf",
        ],
        "devs" => &[
            "Docker",
            "Tailscale",
            "Starship",
            "Mise",
            "Node Version Manager",
            "PyEnv",
            "ZeroTier",
            "Virt-Manager",
        ],
        "devs/ides" => &["NeoVim", "Visual Studio Code", "Zed", "Sublime Text"],
        "utils" => &[
            "OBS Studio",
            "Bottles",
            "Flatseal",
            "Warehouse",
            "Bazaar",
            "LACT",
            "EasyEffects",
            "Mission Center",
            "Nerd Fonts",
            "VLC",
            "Waydroid",
        ],
        "office" => &[
            "Blender",
            "Krita",
            "gimp",
            "Inkscape",
            "Kdenlive",
            "DaVinci Resolve",
            "onlyoffice",
            "obsidian",
        ],
        "chat" => &["Telegram", "Discord", "Signal Desktop", "slack"],
        "drivers" => &[
            "Nvidia Drivers (Open Modules)",
            "Nvidia Drivers",
            "ROCm",
            "Xpadneo",
        ],
        "extra" => &[
            "ZRAM/ZSWAP",
            "EarlyOOM",
            "Preload",
            "Ananicy-cpp",
            "CachyOS Kernel",
            "codecfix",
            "ufw",
            "Touchégg",
        ],
        "repos" => &["Chaotic AUR", "Paru", "Flathub", "Cargo"],
        "sysadm" => &["Topgrade", "CPU-X", "Cockpit Server", "Termius"],
        "utils/peripherals" => &["OpenRGB", "OpenRazer", "Solaar", "Piper", "Input Remapper"],
        "edu" => &["Stellarium", "GeoGebra"],
        _ => &[],
    }
}

/// One software recommendation card. `install` is the resolved install command
/// (LinuxToys engine or native fallback), or `None` when the entry is repo-only.
fn card(pkg: &'static Pkg, status: Status, install: Option<String>) -> Element<'static, Message> {
    let s = cosmic::theme::spacing();
    let installed = status == Status::Installed;

    let mut title_row = widget::Row::with_capacity(3)
        .spacing(s.space_xxs)
        .align_y(Alignment::Center);
    title_row = title_row.push(widget::text::body(pkg.name).width(Length::Fill));
    if installed {
        title_row = title_row.push(widget::text::caption("✓").class(cosmic::theme::Text::Accent));
    }
    if pkg.broken {
        title_row = title_row.push(widget::text::caption("⚠"));
    }

    let mut col = widget::Column::with_capacity(4).spacing(s.space_xs);
    col = col.push(title_row);
    if !pkg.host.is_empty() {
        col = col.push(widget::text::caption(pkg.host));
    }

    let mut actions = widget::Row::with_capacity(3).spacing(s.space_xs);
    if let Some(cmd) = install.clone() {
        let label = if installed {
            "Переустановить"
        } else {
            "Установить"
        };
        let button = if installed {
            widget::button::standard(label)
        } else {
            widget::button::suggested(label)
        };
        actions = actions.push(button.on_press(Message::Install(cmd)));
    }
    if !pkg.url.is_empty() {
        actions = actions
            .push(widget::button::standard("Репо").on_press(Message::Open(pkg.url.to_string())))
            .push(widget::button::text("⧉").on_press(Message::Copy(pkg.url.to_string())));
    }
    col = col.push(actions);

    if installed {
        col = col.push(widget::text::caption("✓ установлено").class(cosmic::theme::Text::Accent));
    } else if let Some(cmd) = install {
        col = col.push(widget::text::caption(cmd));
    }

    widget::container(col)
        .class(cosmic::theme::Container::Card)
        .padding(s.space_s)
        .width(Length::Fixed(250.0))
        .into()
}

/// A dashboard tile: title, description, and one or more (label, suggested, message) buttons.
type Tile = (
    &'static str,
    &'static str,
    Vec<(&'static str, bool, Message)>,
);

/// Gaming control panel — tiles that drive Kira's own stack (kms-hdr, LACT,
/// cosmic-settings) plus a few zero-dependency maintenance actions. We link to
/// existing tools rather than re-implement their controls.
fn dashboard(de: De) -> Element<'static, Message> {
    let s = cosmic::theme::spacing();

    // (title, description, buttons[(label, suggested?, message)])
    let tiles: Vec<Tile> = vec![
        (
            "HDR / широкий гамут",
            "HDR и широкий гамут — нативная панель твоего рабочего стола.",
            vec![("Открыть HDR", true, Message::Launch(hdr_cmd(de).into()))],
        ),
        (
            "Шейдер-кэш",
            "Снести залипшие GL / Vulkan / DXVK кэши. Лечит заикания и краши после смены драйвера.",
            vec![("Очистить", true, Message::Install(SHADER_PURGE.into()))],
        ),
        (
            "GPU — LACT",
            "Тонкая настройка GPU: power limit, частоты, кривые, мониторинг.",
            vec![("Открыть LACT", true, Message::Launch("lact gui".into()))],
        ),
        (
            "Настройки дисплея",
            "Дисплеи, VRR, масштаб — нативные настройки твоего DE.",
            vec![(
                "Открыть настройки",
                true,
                Message::Launch(settings_cmd(de).into()),
            )],
        ),
        (
            "MangoHud",
            "Правка оверлея: fps, frametime, gpu / cpu / vram / power, позиция.",
            vec![(
                "Править конфиг",
                true,
                Message::Install(MANGOHUD_EDIT.into()),
            )],
        ),
        (
            "Proton GE / EM",
            "Папка кастомных Proton-сборок Steam (compatibilitytools.d).",
            vec![("Открыть папку", true, Message::Launch(PROTON_DIR.into()))],
        ),
    ];

    let cards: Vec<Element<Message>> = tiles
        .into_iter()
        .map(|(title, desc, btns)| {
            let mut row = widget::Row::with_capacity(btns.len()).spacing(s.space_xs);
            for (label, suggested, msg) in btns {
                let button = if suggested {
                    widget::button::suggested(label)
                } else {
                    widget::button::standard(label)
                };
                row = row.push(button.on_press(msg));
            }
            widget::container(
                widget::Column::with_capacity(3)
                    .spacing(s.space_xs)
                    .push(widget::text::body(title))
                    .push(widget::text::caption(desc))
                    .push(row),
            )
            .class(cosmic::theme::Container::Card)
            .padding(s.space_s)
            .width(Length::Fixed(300.0))
            .into()
        })
        .collect();

    let grid = widget::flex_row(cards)
        .align_items(Alignment::Start)
        .justify_items(Alignment::Start);

    Element::from(
        widget::scrollable(widget::container(grid).padding([0, 0, s.space_l, 0]))
            .width(Length::Fill)
            .height(Length::Fill),
    )
}

/// Launch a GUI tool detached, swallowing output. Runs via `sh -c` so `~`,
/// pipelines and `&&` work.
fn launch_detached(cmd: &str) {
    let _ = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn spawn(cmd: &str, args: &[&str]) {
    let _ = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Open a terminal, show the install command, wait for confirmation, then run it.
fn run_in_terminal(cmd: &str) {
    let inner = format!(
        "printf '\\n  \\033[1;35m▶ %s\\033[0m\\n\\n' {q}; \
         read -rp '  Enter — выполнить · Ctrl+C — отмена  '; \
         {cmd}; ec=$?; \
         printf '\\n  готово (код %s). Enter — закрыть ' \"$ec\"; read",
        q = shell_quote(cmd),
        cmd = cmd,
    );
    // (terminal, leading args before the shell command)
    let attempts: &[(&str, &[&str])] = &[
        ("cosmic-term", &["-e", "bash", "-lc"]),
        ("alacritty", &["-e", "bash", "-lc"]),
        ("foot", &["bash", "-lc"]),
        ("kitty", &["bash", "-lc"]),
        ("konsole", &["-e", "bash", "-lc"]),
        ("gnome-terminal", &["--", "bash", "-lc"]),
        ("xterm", &["-e", "bash", "-lc"]),
    ];
    for (term, pre) in attempts {
        let ok = Command::new(term)
            .args(*pre)
            .arg(&inner)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok();
        if ok {
            return;
        }
    }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
