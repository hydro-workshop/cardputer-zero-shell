mod ansi;
mod linux;
mod pixel;
mod status;
mod kms;

use status::{Status, invalid};
use std::{env, fs, io::{self, IsTerminal, Write}, os::fd::FromRawFd, path::{Path, PathBuf},
          time::{Duration, Instant}};

const COLORS: [&str; 8] = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
const ITEMS: [&str; 4] = ["apps", "files", "system", "settings"];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Screen { Home, Scope(usize), Lock(bool), Sleep }

struct Config {
    fg: usize, bg: usize, bright: bool, visible: bool, twelve: bool, pixel: bool,
    refresh: u64, idle: u64, lock_idle: u64, selected: usize,
    labels: [String; 4], keys: [u8; 6],
}
impl Default for Config {
    fn default() -> Self {
        Self { fg: 2, bg: 0, bright: true, visible: true, twelve: false, pixel: false,
               refresh: 30, idle: 60, lock_idle: 10, selected: 0,
               labels: ["Apps", "Files", "System", "Settings"].map(str::to_owned), keys: *b"fxzcbl" }
    }
}
fn xdg(name: &str, default: &str) -> PathBuf {
    env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(default))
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
    fn movement(&self) -> String { format!("{}/{}", char::from(self.keys[0]), char::from(self.keys[1])) }
    fn lock_key(&self) -> String { char::from(self.keys[5]).into() }

    fn load(explicit: Option<&Path>, demo: bool) -> io::Result<Self> {
        let default = xdg("XDG_CONFIG_HOME", ".config").join("config.ini");
        let path = explicit.unwrap_or(&default);
        let text = match fs::read_to_string(path) {
            Err(error) if explicit.is_none() && error.kind() == io::ErrorKind::NotFound => String::new(),
            result => result?,
        };
        let mut cfg = Self::default();
        let mut section = "";
        let (mut fixed_idle, mut fixed_lock) = (false, false);
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['#', ';']) { continue; }
            if let Some(header) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                section = header;
                continue;
            }
            let (name, value) = line.split_once('=').ok_or_else(|| invalid("expected config key=value"))?;
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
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
                ("display", "renderer") => cfg.pixel = renderer(value)?,
                ("display", "timeout_seconds") => { cfg.idle = number(value, 0)?; fixed_idle = explicit.is_some(); }
                ("display", "lock_timeout_seconds") => { cfg.lock_idle = number(value, 0)?; fixed_lock = explicit.is_some(); }
                ("status", "visible") => cfg.visible = flag(value)?,
                ("status", "refresh_seconds") => cfg.refresh = number(value, 5)?,
                ("navigation", "default_item") => {
                    cfg.selected = ITEMS.iter().position(|&item| item == value)
                        .ok_or_else(|| invalid("unsupported default item"))?;
                }
                ("labels", name) => {
                    let index = ITEMS.iter().position(|&item| item == name).ok_or_else(|| invalid("unknown label"))?;
                    if !(1..=14).contains(&value.len()) || !value.bytes().all(|b| (32..=126).contains(&b)) {
                        return Err(invalid("labels require 1 to 14 printable ASCII characters"));
                    }
                    cfg.labels[index] = value.into();
                }
                ("keys", name) if ["up", "down", "left", "right", "back", "lock"].contains(&name) => {
                    let index = ["up", "down", "left", "right", "back", "lock"].iter().position(|&k| k == name).unwrap();
                    match value.as_bytes() {
                        [byte] if byte.is_ascii_lowercase() => cfg.keys[index] = *byte,
                        _ => return Err(invalid("keys require one lowercase ASCII character")),
                    }
                }
                _ => {} // Settings outside the Home prototype remain owned by the baseline.
            }
        }
        if cfg.fg == cfg.bg || cfg.keys.iter().enumerate().any(|(i, k)| cfg.keys[..i].contains(k)) {
            return Err(invalid("foreground/background and input bindings must be distinct"));
        }
        if !demo {
            let state = xdg("XDG_STATE_HOME", ".local/state");
            match status::value(state.join("theme")).as_str() {
                "Amber" => (cfg.fg, cfg.bg) = (3, 0),
                "Ice" => (cfg.fg, cfg.bg) = (6, 0),
                "High contrast" => (cfg.fg, cfg.bg) = (7, 0),
                _ => {}
            }
            let update = |file: &str, current| match status::value(state.join(file)).as_str() {
                "on" => true, "off" => false, _ => current,
            };
            cfg.bright = update("bright", cfg.bright);
            cfg.visible = update("status", cfg.visible);
            match status::value(state.join("clock")).as_str() {
                "12h" => cfg.twelve = true, "24h" => cfg.twelve = false, _ => {}
            }
            let timeout = |file, choices: &[u64], fallback| status::value(state.join(file))
                .parse().ok().filter(|n| choices.contains(n)).unwrap_or(fallback);
            if !fixed_idle { cfg.idle = timeout("screen-timeout", &[0,15,30,60,120,300], cfg.idle); }
            if !fixed_lock { cfg.lock_idle = timeout("lock-timeout", &[0,5,10,15,30,60,120], cfg.lock_idle); }
        }
        Ok(cfg)
    }
}

struct Frame<'a> { screen: Screen, selected: usize, status: &'a Status, clock: String, date: String }
impl<'a> Frame<'a> {
    fn new(screen: Screen, selected: usize, status: &'a Status, demo: bool, cfg: &Config) -> Self {
        let (clock, date) = linux::clock(demo, cfg.twelve);
        Self { screen, selected, status, clock, date }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Key { Up, Down, Left, Right, Back, Enter, Tab, Lock, Other }
#[derive(Default)]
struct Input { data: Vec<u8>, deadline: Option<Instant> }
impl Input {
    fn read(&mut self, bytes: &[u8], cfg: &Config) -> Vec<Key> {
        self.data.extend_from_slice(bytes);
        let mut actions = Vec::new();
        let mut at = 0;
        while at < self.data.len() {
            let remaining = &self.data[at..];
            if remaining[0] != 27 {
                let key = match remaining[0] {
                    b'\r' | b'\n' => Key::Enter, b'\t' => Key::Tab,
                    byte => cfg.keys.iter().position(|&key| key == byte).map_or(Key::Other,
                        |i| [Key::Up, Key::Down, Key::Left, Key::Right, Key::Back, Key::Lock][i]),
                };
                actions.push(key);
                at += 1;
            } else if remaining.len() < 2 {
                break;
            } else if !matches!(remaining[1], b'[' | b'O') {
                actions.push(Key::Back);
                at += 1;
            } else if let Some(end) = remaining.iter().take(32).skip(2).position(|b| (64..=126).contains(b)) {
                actions.push(match remaining[2 + end] {
                    b'A' => Key::Up, b'B' => Key::Down, b'D' => Key::Left, b'C' => Key::Right,
                    _ => Key::Other,
                });
                at += 3 + end;
            } else if remaining.len() >= 32 {
                actions.push(Key::Other);
                at += 32;
            } else { break; }
        }
        self.data.drain(..at);
        self.deadline = (!self.data.is_empty()).then(|| Instant::now() + Duration::from_millis(40));
        actions
    }
    fn expire(&mut self, now: Instant) -> Option<Key> {
        let key = self.deadline.filter(|&due| now >= due)
            .map(|_| if self.data == b"\x1b" { Key::Back } else { Key::Other });
        if key.is_some() { *self = Self::default(); }
        key
    }
}

fn renderer(value: &str) -> io::Result<bool> {
    match value { "ansi" => Ok(false), "pixel" => Ok(true), _ => Err(invalid("renderer must be ansi or pixel")) }
}
#[derive(Default)]
struct Options { config: Option<PathBuf>, demo: bool, pixels: Option<bool>, snapshot: Option<PathBuf>, memory_fd: Option<i32> }
impl Options {
    fn read() -> io::Result<Self> {
        let mut args = env::args().skip(1);
        let mut opts = Self::default();
        while let Some(arg) = args.next() {
            let value = args.next().ok_or_else(|| invalid(format!("missing value for {arg}")))?;
            match arg.as_str() {
                "--config" => opts.config = Some(value.into()),
                "--demo" if value == "home" => opts.demo = true,
                "--renderer" => opts.pixels = Some(renderer(&value)?),
                "--snapshot" => opts.snapshot = Some(value.into()),
                "--memory-fd" => opts.memory_fd = Some(value.parse::<i32>().ok().filter(|&n| n >= 3)
                    .ok_or_else(|| invalid("memory proxy requires an inherited fd >= 3"))?),
                _ => return Err(invalid(format!("unsupported argument: {arg} {value}"))),
            }
        }
        if opts.snapshot.is_some() && (!opts.demo || opts.pixels == Some(false) || opts.memory_fd.is_some()) {
            return Err(invalid("PPM snapshot requires --demo home and pixel rendering"));
        }
        Ok(opts)
    }
}

enum Display {
    Ansi(ansi::Ansi),
    Kms(kms::Display, pixel::Pixel),
    Memory(fs::File, Vec<u8>, pixel::Pixel),
}

fn start_ansi(linux: bool, error: Option<&io::Error>) -> io::Result<Display> {
    if let Some(error) = error {
        eprintln!("cardputer-zero-ui-rust: pixel renderer unavailable; using ANSI: {error}");
    }
    Ok(Display::Ansi(ansi::Ansi::enter(linux)?))
}

struct State { screen: Screen, return_to: Screen, selected: usize, idle_since: Instant }
impl State {
    fn interact(&mut self, key: Key) -> bool {
        match self.screen {
            Screen::Home => match key {
                Key::Up => self.selected = (self.selected + 3) % 4,
                Key::Down => self.selected = (self.selected + 1) % 4,
                Key::Enter => self.screen = Screen::Scope(self.selected),
                Key::Lock => self.lock(),
                _ => {},
            },
            Screen::Scope(_) if key == Key::Back => self.screen = Screen::Home,
            Screen::Scope(_) if key == Key::Lock => self.lock(),
            Screen::Lock(true) if key == Key::Enter => { self.screen = self.return_to; return true; }
            Screen::Lock(armed) => self.screen = Screen::Lock(!armed && key == Key::Tab),
            _ => {}
        }
        false
    }
    fn lock(&mut self) {
        self.return_to = self.screen;
        self.screen = Screen::Lock(false);
        self.idle_since = Instant::now();
    }
}

fn loop_ui(cfg: &Config, opts: &Options) -> io::Result<()> {
    let term = env::var("TERM").unwrap_or_default();
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() || term.is_empty() || term == "dumb" {
        return Err(invalid("requires an interactive terminal"));
    }
    let console = term == "linux";
    let signals = linux::Signals::open()?;
    let _terminal = linux::Terminal::enter()?;
    let mut display = if let Some(fd) = opts.memory_fd {
        // The harness passes a dedicated write endpoint and relinquishes ownership in the child.
        let output = unsafe { fs::File::from_raw_fd(fd) };
        Display::Memory(output, vec![0; pixel::W * pixel::H * 2], pixel::Pixel::new(cfg))
    } else if opts.pixels.unwrap_or(cfg.pixel) {
        match kms::Display::open(console && !opts.demo) {
            Ok(backend) => Display::Kms(backend, pixel::Pixel::new(cfg)),
            Err(kms::Failure::Unavailable(error)) => start_ansi(console, Some(&error))?,
            Err(kms::Failure::Restore(error)) => return Err(error),
        }
    } else { start_ansi(console, None)? };
    let initial = Instant::now();
    let mut state = State { screen: Screen::Home, return_to: Screen::Home,
                            selected: cfg.selected, idle_since: initial };
    let mut input = Input::default();
    let mut due_status = initial;
    let mut status = Status::unknown();
    let result = (|| -> io::Result<()> {
        loop {
            let active = !matches!(&display, Display::Kms(backend, _) if !backend.active());
            let now = Instant::now();
            let mut deadlines = Vec::with_capacity(3);
            if active && state.screen != Screen::Sleep {
                let seconds = if matches!(state.screen, Screen::Lock(_)) { cfg.lock_idle } else { cfg.idle };
                if seconds != 0 {
                    let idle_due = state.idle_since + Duration::from_secs(seconds);
                    if now >= idle_due {
                        if !matches!(state.screen, Screen::Lock(_)) { state.lock(); }
                        state.screen = Screen::Sleep;
                        input = Input::default();
                    } else { deadlines.push(idle_due); }
                }
            }
            if active {
                let size = match display { Display::Ansi(_) => linux::size()?, _ => (64, 21) };
                let visible = cfg.visible && size.0 >= 40 && size.1 >= 14 &&
                    matches!(state.screen, Screen::Home | Screen::Lock(_));
                if visible && now >= due_status {
                    status = if opts.demo { Status::demo() } else { Status::collect() };
                    due_status = now + Duration::from_secs(cfg.refresh);
                }
                if visible && !opts.demo { deadlines.push(due_status); }
                if matches!(state.screen, Screen::Lock(_)) && !opts.demo {
                    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default();
                    deadlines.push(now + Duration::from_secs(60 - wall.as_secs() % 60)
                                       - Duration::from_nanos(wall.subsec_nanos().into()));
                }
                if let Some(deadline) = input.deadline { deadlines.push(deadline); }
                let frame = Frame::new(state.screen, state.selected, &status, opts.demo, cfg);
                match &mut display {
                    Display::Ansi(terminal) => terminal.draw(cfg, &frame, size)?,
                    Display::Memory(out, target, pixels) => {
                        pixels.draw(cfg, &frame);
                        let bytes = pixel::copy(pixels, target, pixel::W * 2, 2);
                        if bytes != 0 { out.write_all(&(bytes as u64).to_le_bytes())?; }
                    }
                    Display::Kms(backend, pixels) => {
                        pixels.draw(cfg, &frame);
                        if let Err(error) = backend.present(pixels) {
                            backend.close()?;
                            display = start_ansi(console, Some(&error))?;
                            continue;
                        }
                    }
                }
            }
            let [keystroke, notification] = linux::wait([if active { 0 } else { -1 }, signals.fd()],
                                                       deadlines.into_iter().min())?;
            let mut buffer = [0_u8; 128];
            if notification {
                let n = linux::bytes(signals.fd(), &mut buffer)?;
                if buffer[..n].iter().any(|&sig| !matches!(sig, linux::RESIZE | linux::RELEASE | linux::ACQUIRE)) {
                    return Ok(());
                }
                let mut changed_vt = false;
                if let Display::Kms(backend, pixels) = &mut display {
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
                if changed_vt { input = Input::default(); continue; }
            }
            if let Some(key) = input.expire(Instant::now()) { state.interact(key); }
            if !keystroke { continue; }
            let n = linux::bytes(0, &mut buffer)?;
            if n == 0 { return Ok(()); }
            if !matches!(state.screen, Screen::Lock(_)) { state.idle_since = Instant::now(); }
            if state.screen == Screen::Sleep {
                state.screen = Screen::Lock(false);
                continue;
            }
            for key in input.read(&buffer[..n], cfg) {
                if state.interact(key) { input = Input::default(); break; }
            }
        }
    })();
    if let Display::Kms(backend, _) = &mut display { backend.close()?; }
    result
}

fn run() -> io::Result<()> {
    let opts = Options::read()?;
    let cfg = Config::load(opts.config.as_deref(), opts.demo)?;
    if let Some(path) = &opts.snapshot {
        let mut renderer = pixel::Pixel::new(&cfg);
        renderer.draw(&cfg, &Frame::new(Screen::Home, cfg.selected, &Status::demo(), true, &cfg));
        renderer.snapshot(path)
    } else { loop_ui(&cfg, &opts) }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("cardputer-zero-ui-rust: {error}");
        std::process::exit(1);
    }
}
