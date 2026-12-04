mod ansi;
mod layout;
use layout::Layout;
mod linux;
mod pixel;
mod status;
mod kms;
mod fbdev;
mod files;
mod app;
mod terminal;
mod store;
mod state;
mod gesture;
mod png;
mod wifi;
mod network_manager;
mod updates;
mod timezone;
use state::{State, TIMEOUTS, TIMEOUT_FILES, THEMES};

use status::{Status, invalid};
use std::{env, fs, io::{self, IsTerminal, Write}, path::{Path, PathBuf},
          time::{Duration, Instant}};

const VERSION: &str = include_str!("../../VERSION");
const COLORS: [&str; 8] = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
const ITEMS: [&str; 4] = ["apps", "term", "system", "settings"];
const TERM_LABEL: &str = "Term";
const ESC: u8 = 27;
const ALT_TAB: &[u8; 2] = b"\x1b\t";
const ESCAPE_WAIT: Duration = Duration::from_millis(40);

#[derive(Clone, Copy, Eq, PartialEq)]
enum Screen { Home, Apps, Files, Terminal, Store, System, Settings, Wifi, Updates, Timezone, Lock(bool), Sleep }
impl Screen {
    const APP_SCREENS: [Self; 3] = [Self::Files, Self::Terminal, Self::Store];
    fn app(self) -> bool { Self::APP_SCREENS.contains(&self) }
    fn parse(name: &str) -> io::Result<Self> {
        match name {
            "home" => Ok(Self::Home), "apps" => Ok(Self::Apps), "files" => Ok(Self::Files),
            "system" => Ok(Self::System), "settings" => Ok(Self::Settings), "wifi" => Ok(Self::Wifi), "lock" => Ok(Self::Lock(false)),
            "updates" => Ok(Self::Updates), "timezone" => Ok(Self::Timezone),
            _ => Err(invalid(format!("unsupported screen {name}"))),
        }
    }
}

#[derive(Clone)]
struct Config {
    fg: usize, bg: usize, bright: bool, visible: bool, twelve: bool, pixel: bool,
    home_light: bool, layout: Layout, refresh: u64, timeouts: [u64; 3], fixed: [bool; 3], selected: usize,
    labels: [String; 4], files_label: String, keys: [u8; 7], grid: bool, start: Screen,
    base: (usize, usize), theme: usize,
}
impl Default for Config {
    fn default() -> Self {
        Self { fg: 2, bg: 0, bright: true, visible: true, twelve: false, pixel: false,
               home_light: false, layout: Layout::default(), refresh: 30, timeouts: [60, 10, 0], fixed: [false; 3], selected: 0,
               labels: ["Apps", TERM_LABEL, "System", "Settings"].map(str::to_owned), files_label: "Files".into(), keys: *b"fxzcblv",
               grid: true, start: Screen::Home, base: (2, 0), theme: 0 }
    }
}
fn home_dir() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_else(linux::passwd_home)
}
fn xdg(name: &str, default: &str) -> PathBuf {
    env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(default))
        .join("cardputer-zero-ui")
}
fn flag(value: &str) -> io::Result<bool> {
    match value.to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        _ => Err(invalid(format!("unsupported boolean {value}"))),
    }
}
fn number(value: &str, floor: u64) -> io::Result<u64> {
    value.parse::<u64>().ok().filter(|n| (floor..=3600).contains(n))
        .ok_or_else(|| invalid(format!("timeout or refresh out of range: {value}")))
}
impl Config {
    fn set_theme(&mut self, theme: usize) {
        self.theme = theme;
        (self.fg, self.bg) = [self.base, (3, 0), (6, 0), (7, 0)][theme];
    }

    fn key(&self, i: usize) -> String { char::from(self.keys[i]).into() }
    fn movement(&self) -> String { format!("{}/{}", char::from(self.keys[0]), char::from(self.keys[1])) }

    fn load(explicit: Option<&Path>, demo: bool) -> io::Result<Self> {
        let default = xdg("XDG_CONFIG_HOME", ".config").join("config.ini");
        let path = explicit.unwrap_or(&default);
        let text = match fs::read_to_string(path) {
            Err(error) if explicit.is_none() && error.kind() == io::ErrorKind::NotFound => String::new(),
            result => result?,
        };
        let mut cfg = Self::default();
        let mut section = "";
        let mut headers = std::collections::BTreeSet::new();
        let mut entries = std::collections::BTreeSet::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['#', ';']) { continue; }
            if let Some(header) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                if !["display", "status", "navigation", "labels", "keys", "session"].contains(&header) ||
                    !headers.insert(header) { return Err(invalid(format!("invalid config section {header}"))); }
                section = header;
                continue;
            }
            let (name, value) = line.split_once('=').ok_or_else(|| invalid("expected config key=value"))?;
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            if !entries.insert((section, name.clone())) { return Err(invalid("duplicate config option")); }
            match (section, name.as_str()) {
                ("display", "foreground" | "background") => {
                    let color = COLORS.iter().position(|&color| color == value)
                        .ok_or_else(|| invalid("unsupported color"))?;
                    if name == "foreground" { cfg.fg = color; } else { cfg.bg = color; }
                }
                ("display", "bright") => cfg.bright = flag(value)?,
                ("display", "clock") => cfg.twelve = match value {
                    "12h" => true, "24h" => false, _ => return Err(invalid("clock must be 12h or 24h")),
                },
                ("display", "layout") => cfg.layout = Layout::parse(value)
                    .ok_or_else(|| invalid("layout must be collage or retro"))?,
                ("display", "home_theme") => cfg.home_light = match value {
                    "light" => true, "dark" => false, _ => return Err(invalid("home_theme must be dark or light")),
                },
                ("display", "renderer") => cfg.pixel = renderer(value)?,
                ("display", "timeout_seconds" | "lock_timeout_seconds") | ("session", "signout_seconds") => {
                    let i = match name.as_str() { "timeout_seconds" => 0, "lock_timeout_seconds" => 1, _ => 2 };
                    cfg.timeouts[i] = number(value, 0)?;
                    cfg.fixed[i] = explicit.is_some();
                }
                ("navigation", "start_screen") => cfg.start = Screen::parse(value)?,
                ("navigation", "apps_view") => cfg.grid = view(value)?,
                ("status", "visible") => cfg.visible = flag(value)?,
                ("status", "refresh_seconds") => cfg.refresh = number(value, 5)?,
                ("navigation", "default_item") => {
                    let item = if value == "files" { "term" } else { value }; // Previous name of the second Home slot.
                    cfg.selected = ITEMS.iter().position(|&name| name == item)
                        .ok_or_else(|| invalid("unsupported default item"))?;
                }
                ("labels", name) => {
                    if !(1..=14).contains(&value.len()) || !value.bytes().all(|b| (32..=126).contains(&b)) {
                        return Err(invalid("labels require 1 to 14 printable ASCII characters"));
                    }
                    if name == "files" { cfg.files_label = value.into(); }
                    else {
                        let index = ITEMS.iter().position(|&item| item == name).ok_or_else(|| invalid("unknown label"))?;
                        cfg.labels[index] = value.into();
                    }
                }
                ("keys", name) if ["up", "down", "left", "right", "back", "lock", "view"].contains(&name) => {
                    let index = ["up", "down", "left", "right", "back", "lock", "view"].iter().position(|&k| k == name).unwrap();
                    match value.as_bytes() {
                        [byte] if byte.is_ascii_lowercase() => cfg.keys[index] = *byte,
                        _ => return Err(invalid("keys require one lowercase ASCII character")),
                    }
                }
                ("keys", "quit") => {} // Obsolete binding remains accepted.
                _ => return Err(invalid(format!("unknown config option {section}.{name}"))),
            }
        }
        if cfg.fg == cfg.bg {
            return Err(invalid("display.foreground and background must differ"));
        }
        if cfg.keys.iter().enumerate().any(|(i, k)| cfg.keys[..i].contains(k)) {
            return Err(invalid("keys must be distinct lowercase ASCII letters"));
        }
        cfg.base = (cfg.fg, cfg.bg);
        if !demo {
            let state = xdg("XDG_STATE_HOME", ".local/state");
            let theme = status::value(state.join("theme"));
            if let Some(layout) = Layout::parse(&status::value(state.join("layout"))) { cfg.layout = layout; }
            match status::value(state.join("palette")).as_str() {
                "light" => cfg.home_light = true, "dark" => cfg.home_light = false, _ => {}
            }
            cfg.set_theme(THEMES.iter().position(|&name| name == theme).unwrap_or(0));
            let update = |file: &str, current| match status::value(state.join(file)).as_str() {
                "on" => true, "off" => false, _ => current,
            };
            cfg.bright = update("bright", cfg.bright);
            cfg.visible = update("status", cfg.visible);
            match status::value(state.join("clock")).as_str() {
                "12h" => cfg.twelve = true, "24h" => cfg.twelve = false, _ => {}
            }
            if let Ok(grid) = view(&status::value(state.join("view"))) { cfg.grid = grid; }
            for i in 0..3 {
                if !cfg.fixed[i] {
                    let saved = status::value(state.join(TIMEOUT_FILES[i]));
                    if let Some(n) = TIMEOUTS[i].iter().find(|n| n.to_string() == saved) { cfg.timeouts[i] = *n; }
                }
            }
        }
        Ok(cfg)
    }
}

struct Frame<'a> {
    screen: Screen, selected: usize, status: &'a Status, clock: String, date: String,
    lock_clock: String, lock_date: String, state: &'a State, files: Option<&'a files::View>, wifi: Option<wifi::View>,
    timezone: Option<timezone::View>,
    store_offset: u16, store_redraw: Option<Instant>, hold_popup: Option<(gesture::Hold, u8)>, escape_hold: bool,
}
impl<'a> Frame<'a> {
    fn new(state: &'a mut State, status: &'a Status, opts: &Options, cfg: &Config,
           size: (usize, usize), pixels: bool) -> Self {
        let (clock, date, lock_clock, lock_date) = linux::clock(opts.demo.is_some(), cfg.twelve, state.timezone.clock.as_ref());
        let show_files = if state.screen == Screen::Files && (pixels || (size.0 >= 40 && size.1 >= 14)) {
            if let Some(file) = state.files.as_mut() {
                // Use the same width for browser and reader requests; the app
                // receives a separate browser presentation limit.
                let (width, height) = if pixels { (47, 11) } else { (size.0.min(64), size.1.min(21) - 7) };
                let (browser_width, slots, path) = if pixels { (55, pixel::LIST_VISIBLE, 58) }
                    else { (width - 6, height, width) };
                file.viewport((browser_width, slots, path, width, height));
            }
            true
        } else { false };
        if let Some(pane) = state.terminal.as_mut().filter(|_| state.screen == Screen::Terminal) {
            pane.viewport(size, pixels);
        }
        if let Some(pane) = state.store.as_mut().filter(|_| state.screen == Screen::Store) {
            if pixels { pane.viewport(49, pixel::LIST_VISIBLE); }
            else if size.0 >= 40 && size.1 >= 14 { pane.viewport(size.0.min(64) - 2, (size.1 - 7).min(14)); }
        }
        let files = state.files.as_ref().filter(|_| show_files).map(|file| &file.view);
        let wifi = (state.screen == Screen::Wifi && (pixels || (size.0 >= 40 && size.1 >= 14)))
            .then(|| if pixels { state.wifi.view(45, pixel::LIST_VISIBLE) }
                  else { state.wifi.view(size.0.min(64) - 2, size.1.min(21) - 5) });
        let timezone = (state.screen == Screen::Timezone && (pixels || (size.0 >= 40 && size.1 >= 14)))
            .then(|| if pixels { state.timezone.view(47, 4) }
                  else { state.timezone.view(size.0.min(64) - 4, size.1.min(21) - 7) });
        let (store_offset, store_redraw) = state.store.as_ref()
            .filter(|_| pixels && state.screen == Screen::Store)
            .map_or((0, None), |store| pixel::store_motion(store, cfg.layout, Instant::now()));
        Self { screen: state.screen, selected: state.selected, status, clock, date,
               lock_clock, lock_date, state, files, wifi, timezone, store_offset, store_redraw, hold_popup: None, escape_hold: false }
    }
}
fn file_keys(cfg: &Config, preview: bool, escape_hold: bool) -> Vec<(String, &'static str)> {
    let mut keys = vec![(cfg.movement(), "Move")];
    if preview {
        keys.push((format!("{}/Esc", cfg.key(2)), "Back"));
        if escape_hold { keys.push(app_exit_keys(cfg, true)); }
    }
    else {
        keys.push((format!("{}/Enter", cfg.key(3)), "Open"));
        keys.push((cfg.key(2), "Up"));
        keys.push(app_exit_keys(cfg, escape_hold));
    }
    keys
}
fn app_exit_keys(cfg: &Config, escape_hold: bool) -> (String, &'static str) {
    (if escape_hold { "Hold Esc".into() } else { cfg.key(4) }, "Exit")
}

#[derive(Clone, Copy, PartialEq)]
enum Key { Up, Down, Left, Right, Back, Escape, Enter, Tab, Lock, View, Signout, CycleApps, Byte(u8), Other }
#[derive(Default)]
struct Input { data: Vec<u8>, deadline: Option<Instant> }
impl Input {
    fn read(&mut self, bytes: &[u8]) -> Vec<(Key, usize)> {
        let pending = self.data.len();
        self.data.extend_from_slice(bytes);
        let mut actions = Vec::new();
        let mut at = 0_usize;
        while at < self.data.len() {
            let remaining = &self.data[at..];
            let (key, consumed) = if remaining[0] != 27 {
                (match remaining[0] {
                    b'\r' | b'\n' => Key::Enter, b'\t' => Key::Tab,
                    byte => Key::Byte(byte),
                }, 1)
            } else if remaining.len() < 2 {
                break;
            } else if remaining.starts_with(ALT_TAB) {
                (Key::CycleApps, ALT_TAB.len())
            } else if !matches!(remaining[1], b'[' | b'O') {
                (Key::Escape, 1)
            } else if let Some(end) = remaining.iter().take(32).skip(2).position(|b| (64..=126).contains(b)) {
                (match remaining[2 + end] {
                    b'A' => Key::Up, b'B' => Key::Down, b'D' => Key::Left, b'C' => Key::Right,
                    _ => Key::Other,
                }, 3 + end)
            } else if remaining.len() >= 32 {
                (Key::Other, 32)
            } else { break; };
            at += consumed;
            actions.push((key, at.saturating_sub(pending)));
        }
        self.data[..at].fill(0);
        self.data.drain(..at);
        self.deadline = (!self.data.is_empty()).then(|| Instant::now() + ESCAPE_WAIT);
        actions
    }
    fn expire(&mut self, now: Instant) -> Option<Key> {
        let key = self.deadline.filter(|&due| now >= due)
            .map(|_| if self.data == b"\x1b" { Key::Escape } else { Key::Other });
        if key.is_some() { *self = Self::default(); }
        key
    }
}

fn view(value: &str) -> io::Result<bool> {
    match value { "grid" => Ok(true), "list" => Ok(false), _ => Err(invalid("apps_view must be grid or list")) }
}
fn renderer(value: &str) -> io::Result<bool> {
    match value { "ansi" => Ok(false), "pixel" => Ok(true), _ => Err(invalid("renderer must be ansi or pixel")) }
}
#[derive(Default)]
struct Options {
    config: Option<PathBuf>, demo: Option<Screen>, pixels: Option<bool>, snapshot: Option<PathBuf>,
    fixture: Option<PathBuf>, memory_fd: Option<i32>,
}
impl Options {
    fn read() -> io::Result<Self> {
        let mut args = env::args().skip(1);
        let mut opts = Self::default();
        while let Some(arg) = args.next() {
            if arg == "--version" {
                println!("cardputer-zero-ui {}", VERSION.trim());
                std::process::exit(0);
            }
            if arg == "--help" || arg == "-h" {
                println!("usage: cardputer-zero-ui [--version] [--config FILE] [--demo home|apps|files|system|settings|wifi|updates|timezone|lock] [--fixture FILE] [--renderer ansi|pixel] [--snapshot PNG]");
                std::process::exit(0);
            }
            let (name, value) = if let Some((name, value)) = arg.split_once('=') {
                (name, value.to_owned())
            } else {
                let value = args.next().ok_or_else(|| invalid(format!("missing value for {arg}")))?;
                (arg.as_str(), value)
            };
            match name {
                "--config" => opts.config = Some(value.into()),
                "--demo" => opts.demo = Some(Screen::parse(&value)?),
                "--fixture" => opts.fixture = Some(value.into()),
                "--renderer" => opts.pixels = Some(renderer(&value)?),
                "--snapshot" => opts.snapshot = Some(value.into()),
                "--memory-fd" => opts.memory_fd = Some(value.parse::<i32>().ok().filter(|&n| n >= 3)
                    .ok_or_else(|| invalid("memory proxy requires an inherited fd >= 3"))?),
                _ => return Err(invalid(format!("unsupported argument: {arg} {value}"))),
            }
        }
        if opts.snapshot.is_some() && (opts.demo.is_none() || opts.pixels == Some(false) || opts.memory_fd.is_some()) {
            return Err(invalid("snapshot requires --demo and the pixel renderer"));
        }
        if opts.fixture.is_some() && opts.demo.is_none() { return Err(invalid("--fixture requires --demo")); }
        Ok(opts)
    }
}

enum Native {
    Kms(kms::Display),
    Fb(fbdev::Display),
}
impl Native {
    fn open(eligible: bool) -> Result<Self, kms::Failure> {
        if !eligible || unsafe { linux::getuid() == 0 || linux::getuid() != linux::geteuid() } {
            return Err(invalid("requires the unprivileged authenticated tty1 login profile").into());
        }
        match kms::Display::open(eligible) {
            Ok(kms) => Ok(Self::Kms(kms)),
            Err(kms::Failure::Unavailable(drm)) => match fbdev::Display::open() {
                Ok(fb) => Ok(Self::Fb(fb)),
                Err(kms::Failure::Unavailable(fb)) => Err(invalid(format!("drm: {drm}; fbdev: {fb}")).into()),
                Err(restore) => Err(restore),
            },
            Err(restore) => Err(restore),
        }
    }
    fn active(&self) -> bool {
        match self { Self::Kms(k) => k.active(), Self::Fb(f) => f.active() }
    }
    fn present(&mut self, pixels: &pixel::Pixel) -> io::Result<()> {
        match self { Self::Kms(k) => k.present(pixels), Self::Fb(f) => f.present(pixels) }
    }
    fn switch(&mut self, signal: u8) -> Result<(), kms::Failure> {
        match self { Self::Kms(k) => k.switch(signal), Self::Fb(f) => f.switch(signal) }
    }
    fn close(&mut self) -> io::Result<()> {
        match self { Self::Kms(k) => k.close(), Self::Fb(f) => f.close() }
    }
}

enum Display {
    Ansi(ansi::Ansi),
    Native(Native, pixel::Pixel),
    Memory(fs::File, Vec<u8>, pixel::Pixel),
}

fn start_ansi(linux: bool, error: Option<&io::Error>) -> io::Result<Display> {
    if let Some(error) = error {
        eprintln!("cardputer-zero-ui-rust: pixel renderer unavailable; using ANSI: {error}");
    }
    Ok(Display::Ansi(ansi::Ansi::enter(linux)?))
}

fn set_timezone(zone: &str, terminal: &mut linux::Terminal, signals: &linux::Signals)
    -> io::Result<(timezone::Outcome, Option<i32>)>
{
    use std::{io::Read, os::unix::process::ExitStatusExt, thread};
    use timezone::Outcome;

    if unsafe { linux::getuid() == 0 || linux::getuid() != linux::geteuid() } {
        return Ok((Outcome::Denied, None));
    }
    terminal.authentication(true)?;
    let result = (|| {
        ansi::authentication_prompt()?;
        let Ok(mut child) = timezone::set_command(zone).spawn() else { return Ok((Outcome::Error, None)); };
        let errors = child.stderr.take().unwrap();
        let diagnostic = thread::Builder::new().spawn(move || {
            let mut text = String::new();
            let _ = errors.take(4096).read_to_string(&mut text);
            text
        });
        let limit = Instant::now() + Duration::from_secs(125);
        let result = (|| {
            loop {
                let now = Instant::now();
                let [ready] = linux::wait([signals.fd()], Some(limit.min(now + Duration::from_millis(50))))?;
                if ready {
                    let mut bytes = [0u8; 128];
                    let count = linux::bytes(signals.fd(), &mut bytes)?;
                    if bytes[..count].iter().any(|sig| matches!(sig, 1 | 3 | 15 | 20)) {
                        return Ok((Outcome::Cancelled, Some(0)));
                    }
                    if bytes[..count].contains(&2) { return Ok((Outcome::Cancelled, None)); }
                }
                if let Some(status) = child.try_wait()? {
                    let text = diagnostic.ok().and_then(|reader| reader.join().ok()).unwrap_or_default();
                    let outcome = if status.success() { Outcome::Applied }
                        else if status.signal() == Some(2) { Outcome::Cancelled }
                        else { timezone::failure(&text) };
                    return Ok((outcome, None));
                }
                if Instant::now() >= limit { return Ok((Outcome::Error, None)); }
            }
        })();
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    })();
    terminal.authentication(false)?;
    result
}

fn gesture_foreground(console: bool, display: &Display) -> bool {
    #[cfg(cz_test)]
    if env::var_os("CZ_TEST_TTY").is_some() { return true; }
    !console || !matches!(display, Display::Ansi(_)) || kms::Vt::foreground().is_ok()
}

fn cycle_app_input(state: &mut State, mut tail: &[u8]) {
    state.cycle_apps();
    while let Some(next) = tail.strip_prefix(ALT_TAB) {
        state.cycle_apps();
        tail = next;
    }
    // Other buffered bytes belonged to the previous focus (e.g. a password).
}

fn loop_ui(mut cfg: Config, opts: &Options, fixture: Vec<String>) -> io::Result<i32> {
    let term = env::var("TERM").unwrap_or_default();
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() || term.is_empty() || term == "dumb" {
        return Err(invalid("an interactive ANSI terminal is required"));
    }
    let console = term == "linux";
    let local = opts.demo.is_none() && linux::tty1(0) && linux::tty1(1);
    let managed = local && env::var("CARDPUTER_UI_TTY1_SESSION").as_deref() == Ok("1");
    let mut gesture = if local { gesture::GestureWatch::open().ok() } else { None };
    let signals = linux::Signals::open()?;
    let mut terminal = linux::Terminal::enter(managed)?;
    let mut display = if let Some(fd) = opts.memory_fd {
        let output = linux::duplicate(fd)?;
        Display::Memory(output, vec![0; pixel::W * pixel::H * 2], pixel::Pixel::new(&cfg))
    } else if opts.pixels.unwrap_or(cfg.pixel) {
        match Native::open(console && managed) {
            Ok(backend) => Display::Native(backend, pixel::Pixel::new(&cfg)),
            Err(kms::Failure::Unavailable(error)) => start_ansi(console, Some(&error))?,
            Err(kms::Failure::Restore(error)) => return Err(error),
        }
    } else { start_ansi(console, None)? };
    let directory = opts.demo.is_none().then(|| xdg("XDG_STATE_HOME", ".local/state"));
    let mut state = State::new(&cfg, fixture, directory, managed, opts.demo.is_some());
    state.updates.enable(managed);
    let mut last_input = state.idle_since;
    let mut input = Input::default();
    let mut terminal_escape: Option<Instant> = None;
    let mut due_status = last_input;
    let mut due_home_wifi = last_input;
    let mut home_probe: Option<status::HomeProbe> = None;
    let mut was_wifi_visible = false;
    let mut status = Status::unknown();
    let mut gesture_screen = None;
    let result = (|| -> io::Result<i32> {
        loop {
            let active = !matches!(&display, Display::Native(backend, _) if !backend.active());
            let now = Instant::now();
            let mut deadlines = Vec::with_capacity(5);
            state.wifi.poll();
            state.timezone.poll();
            state.pump_apps();
            if state.wifi.busy() || state.timezone.busy() { deadlines.push(now + Duration::from_millis(100)); }
            let signout_due = (managed && cfg.timeouts[2] != 0)
                .then(|| state.last_session + Duration::from_secs(cfg.timeouts[2]));
            if let Some(due) = signout_due {
                if now >= due { return Ok(75); }
                deadlines.push(due);
            }
            if state.screen != Screen::Sleep {
                let locked = matches!(state.screen, Screen::Lock(_));
                let seconds = cfg.timeouts[usize::from(locked)];
                if seconds != 0 {
                    let since = if locked { state.idle_since } else { last_input };
                    let idle_due = since + Duration::from_secs(seconds);
                    if now >= idle_due {
                        state.lock();
                        state.screen = Screen::Sleep;
                        input = Input::default();
                    } else { deadlines.push(idle_due); }
                }
            }
            let gesture_active = active && (gesture.is_none() || gesture_foreground(console, &display));
            let in_app = gesture_active && state.screen.app();
            if let Some(watch) = &mut gesture {
                if !gesture_active || matches!(state.screen, Screen::Lock(_) | Screen::Sleep) { watch.clear(); }
                else if gesture_screen != Some(state.screen) { watch.clear_escape(); }
            }
            gesture_screen = Some(state.screen);
            let size = match display { Display::Ansi(_) => linux::size()?, _ => (64, 21) };
            if !active || state.screen != Screen::Terminal { terminal_escape = None; }
            deadlines.extend(terminal_escape);
            terminal.capture(active && state.screen == Screen::Terminal)?;
            if active {
                let big = size.0 >= 40 && size.1 >= 14;
                let collage_status = cfg.layout == layout::Layout::Collage && matches!(state.screen, Screen::Home | Screen::Apps | Screen::Files
                    | Screen::Settings | Screen::Wifi | Screen::Updates | Screen::Timezone | Screen::Lock(_)
                    | Screen::System | Screen::Store)
                    && !matches!(display, Display::Ansi(_));
                let visible = big && (state.screen == Screen::System || (cfg.visible &&
                    (collage_status || matches!(state.screen, Screen::Home | Screen::Lock(_)))));
                if visible && now >= due_status {
                    let prior_home = status.home.take();
                    status = if opts.demo.is_some() { Status::demo() } else {
                        let mut refreshed = Status::collect();
                        refreshed.home = prior_home;
                        refreshed
                    };
                    due_status = now + Duration::from_secs(cfg.refresh);
                }
                if visible && opts.demo.is_none() { deadlines.push(due_status); }
                let wifi_visible = visible && opts.demo.is_none() && (collage_status ||
                    (!matches!(display, Display::Ansi(_)) && matches!(state.screen, Screen::System | Screen::Lock(_))));
                if wifi_visible {
                    if !was_wifi_visible || now >= due_home_wifi {
                        if home_probe.is_none() { home_probe = status::HomeProbe::open(); }
                        if let Some(probe) = &mut home_probe { probe.refresh(); }
                        due_home_wifi = now + Duration::from_secs(cfg.refresh);
                    }
                    if let Some(probe) = &mut home_probe {
                        if let Some(sample) = probe.poll() { status.home = sample; }
                        if probe.pending { deadlines.push(now + Duration::from_millis(80)); }
                    }
                    deadlines.push(due_home_wifi);
                }
                was_wifi_visible = wifi_visible;
                if big && matches!(state.screen, Screen::Lock(_)) && opts.demo.is_none() {
                    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default();
                    deadlines.push(Instant::now() + Duration::from_secs(60 - wall.as_secs() % 60)
                                       - Duration::from_nanos(wall.subsec_nanos().into()));
                }
                if let Some(deadline) = input.deadline { deadlines.push(deadline); }
                let mut frame = Frame::new(&mut state, &status, opts, &cfg, size, !matches!(display, Display::Ansi(_)));
                if let Some(watch) = &gesture {
                    frame.escape_hold = watch.escape_available();
                    let sampled = Instant::now();
                    let (popup, redraw_after) = watch.popup(in_app);
                    frame.hold_popup = popup;
                    deadlines.extend(redraw_after.map(|delay| sampled + delay));
                }
                deadlines.extend(frame.store_redraw);
                match &mut display {
                    Display::Ansi(terminal) => terminal.draw(&cfg, &frame, size)?,
                    Display::Memory(out, target, pixels) => {
                        pixels.draw(&cfg, &frame);
                        let bytes = pixel::copy(pixels, target, pixel::W * 2, 2);
                        if bytes != 0 {
                            #[cfg(cz_test)]
                            if let Some(dest) = env::var_os("CZ_TEST_MEMORY_IMAGE") { png::write(Path::new(&dest), &pixels.data)?; }
                            out.write_all(&(bytes as u64).to_le_bytes())?;
                        }
                    }
                    Display::Native(backend, pixels) => {
                        pixels.draw(&cfg, &frame);
                        if let Err(error) = backend.present(pixels) {
                            backend.close()?;
                            display = start_ansi(console, Some(&error))?;
                            continue;
                        }
                    }
                }
            }
            let gesture_fd = gesture.as_ref().map_or(-1, |watch| watch.fd());
            let deadline = deadlines.into_iter().min();
            // Keep draining hidden panes (notably Term's PTY) without constructing or
            // repainting the visible frame just because a hidden command produced output.
            let [keystroke, notification, hold, update_done, _, _, _] = loop {
                let [files_fd, terminal_fd, store_fd] = Screen::APP_SCREENS.map(|app| state.app_fd(app));
                let app_deadline = [state.files.as_ref().and_then(files::Files::deadline),
                                    state.terminal.as_ref().and_then(terminal::Terminal::deadline),
                                    state.store.as_ref().and_then(store::Store::deadline)]
                    .into_iter().flatten().min();
                let due = deadline.into_iter().chain(app_deadline).min();
                let ready = linux::wait([if active { 0 } else { -1 }, signals.fd(), gesture_fd,
                    state.updates.fd(), files_fd, terminal_fd, store_fd], due)?;
                let now = Instant::now();
                if ready[..4].iter().any(|&event| event) || !ready[4..].iter().any(|&event| event)
                    || due.is_some_and(|due| now >= due)
                    || (active && Screen::APP_SCREENS.iter().zip(&ready[4..]).any(|(app, &event)| event && *app == state.screen)) {
                    break ready;
                }
                state.pump_apps();
            };
            if update_done {
                state.updates.complete();
                if state.updates.restart() { return Ok(76); }
            }
            let mut buffer = [0_u8; 128];
            if notification {
                let n = linux::bytes(signals.fd(), &mut buffer)?;
                if let Some(&signal) = buffer[..n].iter().find(|&&sig| !matches!(sig, linux::RESIZE | linux::RELEASE | linux::ACQUIRE)) {
                    return Ok(if signal == 2 { 130 } else { 0 });
                }
                let mut changed_vt = false;
                if let Display::Native(backend, pixels) = &mut display {
                    for &sig in &buffer[..n] {
                        if !matches!(sig, linux::RELEASE | linux::ACQUIRE) { continue; }
                        changed_vt = true;
                        match backend.switch(sig) {
                            Ok(()) => {
                                if backend.active() {
                                    unsafe { linux::tcflush(0, 0); }
                                    pixels.invalidate();
                                }
                            }
                            Err(kms::Failure::Unavailable(error)) => {
                                backend.close()?;
                                display = start_ansi(console, Some(&error))?;
                                break;
                            }
                            Err(kms::Failure::Restore(error)) => return Err(error),
                        }
                    }
                }
                if changed_vt {
                    if let Some(watch) = &mut gesture { watch.clear(); }
                    state.wifi.conceal(); state.timezone.conceal(); input = Input::default();
                    terminal_escape = None;
                    continue;
                }
            }
            if signout_due.is_some_and(|due| Instant::now() >= due) { return Ok(75); }
            let front = gesture_active && (!hold || gesture_foreground(console, &display));
            let completed = gesture.as_mut().filter(|_| hold).and_then(|watch| {
                if !front { watch.clear(); }
                watch.ready(in_app && front)
            });
            if let Some(kind) = completed {
                if front && !matches!(state.screen, Screen::Lock(_) | Screen::Sleep) {
                    match kind {
                        gesture::Hold::Tab => state.lock(),
                        gesture::Hold::Escape => state.close_app(),
                    }
                    input = Input::default();
                    terminal_escape = None;
                    unsafe { linux::tcflush(0, 0); }
                    continue;
                }
            }
            let app_columns = if matches!(display, Display::Ansi(_)) { state::grid(size.0) }
                              else { state::PIXEL_APP_COLUMNS };
            let escape_hold = gesture.as_ref().is_some_and(gesture::GestureWatch::escape_available);
            if terminal_escape.is_some_and(|due| Instant::now() >= due) {
                terminal_escape = None;
                if let Some(pane) = state.terminal.as_mut() { pane.input(&[ESC]); }
            }
            if let Some(key) = input.expire(Instant::now()) {
                state.interact(key, &mut cfg, app_columns, escape_hold);
            }
            if !keystroke { continue; }
            let n = linux::bytes(0, &mut buffer)?;
            if n == 0 { return Ok(0); }
            last_input = Instant::now();
            if state.screen == Screen::Sleep {
                state.lock();
                continue;
            }
            let mut terminal_start = (state.screen == Screen::Terminal).then_some(0);
            if terminal_start.is_none() {
                for (key, consumed) in input.read(&buffer[..n]) {
                    if key == Key::CycleApps {
                        cycle_app_input(&mut state, &buffer[consumed..n]);
                        input = Input::default();
                        break;
                    }
                    let reset = state.interact(key, &mut cfg, app_columns, escape_hold);
                    if state.signout { buffer[..n].fill(0); return Ok(75); }
                    if reset { input = Input::default(); break; }
                    if state.screen == Screen::Terminal {
                        // The rest of this read belongs to the newly focused PTY.
                        terminal_start = Some(consumed);
                        input = Input::default();
                        break;
                    }
                }
            }
            if let Some(start) = terminal_start.filter(|&start| start < n) {
                state.last_session = last_input;
                let bytes = &buffer[start..n];
                let pending_escape = terminal_escape.take().is_some();
                if pending_escape && bytes[0] == b'\t' {
                    cycle_app_input(&mut state, &bytes[1..]);
                } else {
                    let shortcut = bytes.iter().enumerate().find(|&(i, &byte)|
                        byte == 0x1e || (!escape_hold && byte == 0x1d)
                        || (byte == ESC && bytes.get(i + 1) == Some(&b'\t')));
                    let mut end = shortcut.map_or(bytes.len(), |(i, _)| i);
                    if shortcut.is_none() && bytes.last() == Some(&ESC) {
                        end -= 1;
                        terminal_escape = Some(Instant::now() + ESCAPE_WAIT);
                    }
                    if let Some(pane) = &mut state.terminal {
                        pane.viewport(size, !matches!(display, Display::Ansi(_)));
                        if pending_escape { pane.input(&[ESC]); }
                        pane.input(&bytes[..end]);
                    }
                    if let Some((at, &key)) = shortcut {
                        match key {
                            ESC => cycle_app_input(&mut state, &bytes[at + ALT_TAB.len()..]),
                            0x1d => state.close_terminal(),
                            _ => state.lock(),
                        }
                    }
                }
            }
            buffer[..n].fill(0);
            if let Some(zone) = state.timezone.take_request() {
                if let Display::Native(backend, _) = &mut display { backend.close()?; }
                if let Some(watch) = &mut gesture { watch.clear(); }
                let (outcome, exit) = set_timezone(&zone, &mut terminal, &signals)?;
                if let Some(code) = exit { return Ok(code); }
                state.timezone.finish(&zone, outcome);
                last_input = Instant::now();
                state.last_session = last_input;
                match &mut display {
                    Display::Ansi(ansi) => ansi.resume()?,
                    Display::Memory(_, _, pixels) => pixels.invalidate(),
                    Display::Native(backend, pixels) => match Native::open(console && managed) {
                        Ok(new) => { *backend = new; pixels.invalidate(); }
                        Err(kms::Failure::Unavailable(error)) => display = start_ansi(console, Some(&error))?,
                        Err(kms::Failure::Restore(error)) => return Err(error),
                    },
                }
            }
        }
    })();
    if let Display::Native(backend, _) = &mut display { backend.close()?; }
    result
}

fn run() -> io::Result<i32> {
    if env::args_os().nth(1).is_some_and(|arg| arg == "--bootstrap-stock") {
        use std::os::unix::process::CommandExt;
        use std::process::Command;

        if env::args_os().len() != 2 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Use --bootstrap-stock without arguments"));
        }
        let mut installer = Command::new("/usr/bin/python3");
        installer.args(["-IB", "-c", include_str!("stock_bootstrap.py")]).env_clear();
        for name in ["SUDO_TTY", "SUDO_UID"] {
            if let Some(value) = env::var_os(name) {
                installer.env(name, value);
            }
        }
        return Err(installer.exec());
    }
    let opts = Options::read()?;
    let mut cfg = Config::load(opts.config.as_deref(), opts.demo.is_some())?;
    if let Some(screen) = opts.demo { cfg.start = screen; }
    let mut fixture = Vec::new();
    if let Some(path) = &opts.fixture {
        let text = fs::read_to_string(path)?;
        if !text.is_ascii() { return Err(invalid("fixture requires ASCII")); }
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') { continue; }
            if line.len() > 32 || !line.bytes().all(|b| (32..=126).contains(&b)) {
                return Err(invalid("fixture names must be at most 32 printable ASCII characters"));
            }
            fixture.push(line.into());
        }
    }
    if let Some(path) = &opts.snapshot {
        let mut renderer = pixel::Pixel::new(&cfg);
        let mut state = State::new(&cfg, fixture, None, false, true);
        let status = Status::demo();
        renderer.draw(&cfg, &Frame::new(&mut state, &status, &opts, &cfg, (64, 21), true));
        png::write(path, &renderer.data)?;
        Ok(0)
    } else { loop_ui(cfg, &opts, fixture) }
}

fn main() {
    // These library traces can dump D-Bus method arguments, including Wi-Fi
    // credentials. Clear them before starting any threads or calling GLib.
    for trace in ["LIBNM_CLIENT_DEBUG", "LIBNM_CLIENT_DEBUG_FILE", "G_DBUS_DEBUG"] {
        unsafe { env::remove_var(trace); }
    }
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("cardputer-zero-ui: {error}");
            std::process::exit(1);
        }
    }
}
