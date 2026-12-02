use crate::{Config, Key, Screen, SWITCH_KEY, files::Files, terminal::Terminal, store::Store, timezone::Timezone, updates::Updates, wifi::Wifi};
use std::{borrow::Cow, fs::{self, DirBuilder, File, OpenOptions}, io::{self, Write}, os::unix::fs::{DirBuilderExt, OpenOptionsExt},
          path::{Path, PathBuf}, time::Instant};

pub const TIMEOUTS: [&[u64]; 3] = [&[0, 15, 30, 60, 120, 300], &[0, 5, 10, 15, 30, 60, 120],
                                 &[0, 120, 300, 600, 900, 1800]];
pub const TIMEOUT_FILES: [&str; 3] = ["screen-timeout", "lock-timeout", "signout-timeout"];
pub const THEMES: [&str; 4] = ["Default", "Amber", "Ice", "High contrast"];
const SETTINGS: [&str; 8] = ["Apps view", "Clock", "Home / lock status", "Bright text", "Theme",
                             "Screen timeout", "Lock timeout", "Sign-out timeout"];

fn delta(key: Key) -> isize { isize::from(key == Key::Down) - isize::from(key == Key::Up) }
fn cycle(index: usize, shift: isize, len: usize) -> usize { (index as isize + shift).rem_euclid(len as isize) as usize }
pub fn grid(width: usize) -> usize { if width >= 54 { 3 } else { 2 } }
pub fn viewport_start(selected: usize, count: usize, columns: usize, visible: usize) -> usize {
    (selected / columns).saturating_sub(visible / 2).min(count.div_ceil(columns).saturating_sub(visible)) * columns
}

pub fn app_label(name: &str, columns: usize) -> Cow<'_, str> {
    let mut label = if name.bytes().all(|byte| (32..=126).contains(&byte)) { Cow::Borrowed(name) }
        else { Cow::Owned(name.chars().map(|ch| if ch.is_ascii_graphic() || ch == ' ' { ch } else { '?' }).collect()) };
    if label.len() > columns {
        label.to_mut().truncate(columns.saturating_sub(3));
        label.to_mut().push_str(&"..."[..columns.min(3)]);
    }
    label
}

fn on(value: bool) -> &'static str { if value { "On" } else { "Off" } }

pub struct State {
    pub screen: Screen,
    pub return_to: Screen,
    pub selected: usize,
    pub idle_since: Instant,
    pub last_session: Instant,
    pub managed: bool,
    pub apps: Vec<String>,
    pub installed: bool,
    pub app: usize,
    pub settings: usize,
    pub notice: String,
    pub confirm: bool,
    pub signout: bool,
    pub files: Option<Files>,
    pub terminal: Option<Terminal>,
    pub store: Option<Store>,
    demo: bool,
    pub wifi: Wifi,
    pub updates: Updates,
    pub timezone: Timezone,
    files_origin: Screen,
    terminal_origin: Screen,
    store_origin: Screen,
    running_origin: Screen,
    running_selected: Option<Screen>,
    directory: Option<PathBuf>,
}

impl State {
    pub fn new(cfg: &Config, fixture: Vec<String>, directory: Option<PathBuf>, managed: bool, demo: bool) -> Self {
        let installed = fixture.is_empty();
        let now = Instant::now();
        let mut wifi = Wifi::new(demo);
        if cfg.start == Screen::Wifi { wifi.scan(); }
        let mut timezone = Timezone::new(demo);
        if cfg.start == Screen::Timezone { timezone.open(); }
        Self { screen: cfg.start, return_to: Screen::Home, selected: cfg.selected, idle_since: now,
               last_session: now, managed, apps: if installed { vec![cfg.files_label.clone(), crate::TERM_LABEL.into(), "Store".into()] } else { fixture },
               installed, app: 0, settings: 0, notice: String::new(), confirm: false, signout: false,
               files: if cfg.start == Screen::Files { Some(Files::open()) } else { None },
               terminal: None, store: None, demo,
               files_origin: Screen::Apps, terminal_origin: Screen::Apps, store_origin: Screen::Apps,
               running_origin: Screen::Home, running_selected: None, directory, wifi, updates: Updates::new(demo), timezone }
    }

    pub fn interact(&mut self, key: Key, cfg: &mut Config, width: usize, escape_hold: bool) -> bool {
        if key == Key::Byte(b'R') && matches!(self.screen, Screen::Home | Screen::Apps) {
            self.last_session = Instant::now();
            self.running_origin = self.screen;
            self.screen = Screen::Running;
            return true;
        }
        if key == Key::Byte(SWITCH_KEY) && !matches!(self.screen, Screen::Lock(_) | Screen::Sleep) {
            if self.screen == Screen::Home { return false; }
            self.switch_apps();
            return true;
        }
        let tap_escape = key == Key::Escape;
        let key = if tap_escape { Key::Back } else { key };
        if self.screen == Screen::Wifi && self.wifi.typing() {
            self.last_session = Instant::now();
            self.wifi.interact(key);
            return false;
        }
        if self.screen == Screen::Timezone && (self.timezone.typing() || key == Key::Byte(b'/')) {
            self.last_session = Instant::now();
            if !self.timezone.interact(key) { self.screen = Screen::Settings; }
            return self.timezone.applying();
        }
        let key = match key {
            Key::Byte(b'r') if self.screen == Screen::Store => key,
            Key::Byte(b'S') => Key::Signout,
            Key::Byte(byte) => cfg.keys.iter().position(|&key| key == byte).map_or(Key::Other,
                |i| [Key::Up, Key::Down, Key::Left, Key::Right, Key::Back, Key::Lock, Key::View][i]),
            key => key,
        };
        if let Screen::Lock(armed) = self.screen {
            if self.confirm {
                self.confirm = false;
                self.signout = self.managed && key == Key::Enter;
                return true;
            }
            if key == Key::Signout && self.managed {
                self.screen = Screen::Lock(false);
                self.confirm = true;
                return true;
            }
            if armed && key == Key::Enter {
                self.screen = self.return_to;
                return true;
            }
            self.screen = Screen::Lock(!armed && key == Key::Tab);
            return false;
        }
        if !matches!(key, Key::Other | Key::Tab) { self.last_session = Instant::now(); }
        if key == Key::Lock { self.lock(); return false; }
        self.notice.clear();
        if self.screen == Screen::Files {
            if let Some(files) = &mut self.files {
                if key == Key::Back && !files.view.body.preview() {
                    if !tap_escape && !escape_hold { self.close_app(); }
                } else if !files.interact(key) {
                    self.close_app();
                }
            }
            return false;
        }
        if self.screen == Screen::Store {
            if key == Key::Back && self.store.as_ref().is_none_or(|s| s.view.details.is_none()) {
                if !tap_escape && !escape_hold { self.close_store(); }
            }
            else if let Some(store) = &mut self.store { store.interact(key); }
            return false;
        }
        if self.screen == Screen::Wifi {
            if !self.wifi.interact(key) { self.screen = Screen::Settings; }
            return false;
        }
        if self.screen == Screen::Timezone {
            if !self.timezone.interact(key) { self.screen = Screen::Settings; }
            return self.timezone.applying();
        }
        if self.screen == Screen::Updates {
            if key == Key::Back { self.screen = Screen::Settings; }
            if matches!(key, Key::Enter | Key::Right) { self.updates.activate(); }
            return false;
        }
        if key == Key::Back {
            self.screen = if self.screen == Screen::Running { self.running_origin } else { Screen::Home };
            return false;
        }
        let mut step = delta(key);
        match self.screen {
            Screen::Home => {
                self.selected = cycle(self.selected, step, 4);
                if key == Key::Enter {
                    self.screen = [Screen::Apps, Screen::Terminal, Screen::System, Screen::Settings][self.selected];
                    if self.screen == Screen::Terminal { self.open_app(Screen::Terminal, Screen::Home); }
                }
            }
            Screen::Apps => {
                if key == Key::View { self.edit(cfg, 0, key); }
                else if key == Key::Enter && self.installed {
                    if let Some(&app) = Screen::APP_SCREENS.get(self.app) {
                        self.open_app(app, Screen::Apps);
                    }
                }
                else if !self.apps.is_empty() {
                    if cfg.grid {
                        step *= grid(width) as isize;
                        step += isize::from(key == Key::Right) - isize::from(key == Key::Left);
                    }
                    self.app = self.app.saturating_add_signed(step).min(self.apps.len() - 1);
                }
            }
            Screen::Running => {
                let apps = self.running_apps();
                if let Some(current) = self.current_running(&apps) {
                    if matches!(key, Key::Enter | Key::Right) { self.open_app(current, Screen::Running); }
                    else {
                        let index = apps.iter().position(|app| *app == current).unwrap();
                        self.running_selected = Some(apps[cycle(index, step, apps.len())]);
                    }
                }
            }
            Screen::Settings => {
                let count = self.preference_count();
                self.settings = cycle(self.settings, step, count + 3);
                if self.settings == count {
                    if matches!(key, Key::Enter | Key::Right) { self.screen = Screen::Updates; }
                } else if self.settings == count + 1 {
                    if matches!(key, Key::Enter | Key::Right) {
                        self.screen = Screen::Wifi;
                        self.wifi.scan();
                    }
                } else if self.settings == count + 2 {
                    if matches!(key, Key::Enter | Key::Right) {
                        self.screen = Screen::Timezone;
                        self.timezone.open();
                    }
                } else if matches!(key, Key::Enter | Key::Left | Key::Right) {
                    self.edit(cfg, self.settings, key);
                }
            }
            _ => {}
        }
        false
    }

    pub fn app_fd(&self, app: Screen) -> i32 {
        match app {
            Screen::Files => self.files.as_ref().map_or(-1, Files::fd),
            Screen::Terminal => self.terminal.as_ref().map_or(-1, Terminal::fd),
            Screen::Store => self.store.as_ref().map_or(-1, Store::fd),
            _ => -1,
        }
    }

    pub fn running_apps(&self) -> Vec<Screen> {
        Screen::APP_SCREENS.into_iter().filter(|&app| self.app_fd(app) >= 0).collect()
    }

    pub fn current_running(&self, apps: &[Screen]) -> Option<Screen> {
        self.running_selected.filter(|app| apps.contains(app)).or_else(|| apps.first().copied())
    }

    pub fn running_label<'a>(app: Screen, cfg: &'a Config) -> &'a str {
        match app {
            Screen::Files => &cfg.files_label,
            Screen::Terminal => crate::TERM_LABEL,
            Screen::Store => "Store",
            _ => "",
        }
    }

    pub fn switch_apps(&mut self) {
        self.last_session = Instant::now();
        self.notice.clear();
        match self.screen {
            Screen::Home => {},
            Screen::Lock(_) | Screen::Sleep => {},
            _ => {
                if self.screen.app() { self.running_selected = Some(self.screen); }
                self.wifi.conceal();
                self.timezone.conceal();
                self.screen = Screen::Home;
            }
        }
    }

    fn open_app(&mut self, app: Screen, origin: Screen) {
        let start = self.app_fd(app) < 0;
        match app {
            Screen::Files => {
                if start { self.files = Some(Files::open()); }
                self.files_origin = origin;
            }
            Screen::Terminal => {
                if start { self.terminal = Some(Terminal::open(self.demo)); }
                self.terminal_origin = origin;
            }
            Screen::Store => {
                if start { self.store = Some(Store::open()); }
                self.store_origin = origin;
            }
            _ => return,
        }
        self.screen = app;
    }

    pub fn pump_apps(&mut self) {
        let was = Screen::APP_SCREENS.map(|app| self.app_fd(app) >= 0);
        let alive = [self.files.as_mut().is_none_or(|pane| pane.pump(0)),
                     self.terminal.as_mut().is_none_or(Terminal::pump),
                     self.store.as_mut().is_none_or(Store::pump)];
        for (i, app) in Screen::APP_SCREENS.into_iter().enumerate() {
            // Keep a foreground error visible, but don't offer a dead app for resume.
            if !alive[i] || (was[i] && self.app_fd(app) < 0 && self.screen != app) {
                self.close_session(app);
            }
        }
    }

    pub fn close_app(&mut self) { self.close_session(self.screen); }
    pub fn close_store(&mut self) { self.close_session(Screen::Store); }
    pub fn close_terminal(&mut self) { self.close_session(Screen::Terminal); }

    fn close_session(&mut self, app: Screen) {
        let origin = match app {
            Screen::Files => { self.files = None; self.files_origin }
            Screen::Terminal => { self.terminal = None; self.terminal_origin }
            Screen::Store => { self.store = None; self.store_origin }
            _ => return,
        };
        if self.screen == app { self.screen = origin; }
        if self.return_to == app { self.return_to = origin; }
    }

    pub fn lock(&mut self) {
        self.wifi.conceal();
        self.timezone.conceal();
        if !matches!(self.screen, Screen::Lock(_) | Screen::Sleep) { self.return_to = self.screen; }
        self.screen = Screen::Lock(false);
        self.confirm = false;
        self.idle_since = Instant::now();
    }

    pub fn caption(&self) -> &'static str {
        if self.confirm { "Sign out of this session?" }
        else if self.managed { "Shift+S Sign out" } else { "Screen lock only" }
    }

    pub fn prompt(&self) -> &'static str {
        if self.confirm { "Enter Sign out   Esc Cancel" }
        else if self.screen == Screen::Lock(true) { "Enter to resume" } else { "Tab then Enter" }
    }

    pub fn settings_action(&self) -> &'static str {
        if self.settings >= self.preference_count() { "Open" } else { "Change" }
    }

    fn preference_count(&self) -> usize { if self.managed { 8 } else { 7 } }
    pub fn values(&self, cfg: &Config) -> Vec<(&'static str, String)> {
        let mut values = vec![
            if cfg.grid { "Grid" } else { "List" }.into(),
            if cfg.twelve { "12h" } else { "24h" }.into(),
            on(cfg.visible).into(), on(cfg.bright).into(), THEMES[cfg.theme].into(),
        ];
        for i in 0..self.preference_count() - 5 {
            let seconds = cfg.timeouts[i];
            let mut value = if seconds == 0 { "Off".into() }
                else if i == 2 && seconds % 60 == 0 { format!("{} min", seconds / 60) }
                else { format!("{seconds} s") };
            if cfg.fixed[i] { value.push_str(" (config)"); }
            values.push(value);
        }
        SETTINGS.into_iter().zip(values).chain([("Updates", String::new()), ("Wi-Fi", "Networks".into()), ("Timezone", String::new())]).collect()
    }

    fn edit(&mut self, cfg: &mut Config, item: usize, key: Key) {
        let shift = if key == Key::Left { -1 } else { 1 };
        let mut next = cfg.clone();
        let (file, value, description) = match item {
            0 => { next.grid = !cfg.grid; ("view", if next.grid { "grid" } else { "list" }.into(), "view") }
            1 => { next.twelve = !cfg.twelve; ("clock", if next.twelve { "12h" } else { "24h" }.into(), "clock") }
            2 => { next.visible = !cfg.visible; ("status", on(next.visible).to_ascii_lowercase(), "status") }
            3 => { next.bright = !cfg.bright; ("bright", on(next.bright).to_ascii_lowercase(), "bright") }
            4 => {
                next.set_theme(cycle(cfg.theme, shift, THEMES.len()));
                ("theme", THEMES[next.theme].into(), "theme")
            }
            _ => {
                let i = item - 5;
                if cfg.fixed[i] { return; }
                let mut choices = TIMEOUTS[i].to_vec();
                let current = cfg.timeouts[i];
                let at = match choices.binary_search(&current) {
                    Ok(at) => at, Err(at) => { choices.insert(at, current); at }
                };
                next.timeouts[i] = choices[cycle(at, shift, choices.len())];
                (TIMEOUT_FILES[i], next.timeouts[i].to_string(), ["screen timeout", "lock timeout", "sign-out timeout"][i])
            }
        };
        if let Some(directory) = &self.directory {
            if save(directory, file, &value).is_err() {
                self.notice = format!("Could not save {description}");
                return;
            }
        }
        *cfg = next;
    }
}

fn save(directory: &Path, name: &str, value: &str) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
    let dir = File::open(directory)?;
    let mut attempt = 0;
    let (mut output, temporary) = loop {
        let path = directory.join(format!(".cz-pref-{}-{attempt}", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(output) => break (output, path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempt < 64 => attempt += 1,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        writeln!(output, "{value}")?;
        output.sync_all()?;
        fs::rename(&temporary, directory.join(name))?;
        dir.sync_all()
    })();
    if result.is_err() { let _ = fs::remove_file(temporary); }
    result
}
