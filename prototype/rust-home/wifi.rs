use crate::Key;
use std::{sync::mpsc::{self, Receiver, TryRecvError}, thread};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Security { Open, Psk, Sae, Other }

#[derive(Clone, PartialEq, Eq)]
pub struct Active {
    pub owner: String,
    pub path: String,
    pub uuid: String,
}

pub struct Connection {
    pub active: Active,
    pub message: &'static str,
    pub saved: Option<String>,
}

#[derive(Clone)]
pub struct SavedNetwork {
    pub uuid: String,
    pub path: String,
    pub owner: String,
    pub version: u64,
    pub name: String,
    pub autojoin: bool,
    pub active: bool,
    pub available: bool,
}

#[derive(Clone, Copy)]
pub enum SavedAction { Join, Toggle, Forget }

fn printable(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| if (32..=126).contains(&byte) { char::from(byte) } else { '?' }).collect()
}

impl SavedNetwork {
    fn label(&self) -> String { printable(self.name.as_bytes()) }
    fn status(&self) -> &'static str {
        if self.active { "On" } else if self.available { "Nearby" } else { "Away" }
    }
    fn first_action(&self) -> usize { usize::from(!self.active && !self.available) }
    fn autojoin(&self) -> &'static str { if self.autojoin { "On" } else { "Off" } }
}

#[derive(Clone)]
pub struct Network {
    pub ssid: Vec<u8>,
    pub device: String,
    pub bssid: String,
    pub security: Security,
    pub strength: u8,
    pub active: Option<Active>,
    pub profile: Option<String>,
    pub ambiguous: bool,
}

impl Network {
    fn label(&self) -> String {
        printable(&self.ssid)
    }

    fn kind(&self) -> &'static str {
        if self.active.is_some() { return "On"; }
        if self.ambiguous { return "Saved?"; }
        if self.profile.is_some() { return "Saved"; }
        match self.security {
            Security::Open => "Open",
            Security::Psk => "WPA",
            Security::Sae => "WPA3",
            Security::Other => "Other",
        }
    }
}

pub struct Password {
    bytes: [u8; 65],
    len: usize,
}

impl Default for Password {
    fn default() -> Self { Self { bytes: [0; 65], len: 0 } }
}

impl Password {
    pub fn as_ptr(&self) -> *const std::ffi::c_char { self.bytes.as_ptr().cast() }

    fn valid(&self, security: Security) -> bool {
        if security == Security::Sae { return (1..=63).contains(&self.len); }
        (8..=63).contains(&self.len) ||
            (security == Security::Psk && self.len == 64 && self.bytes[..64].iter().all(u8::is_ascii_hexdigit))
    }

    fn push(&mut self, byte: u8) {
        if self.len < 64 {
            self.bytes[self.len] = byte;
            self.len += 1;
        }
    }

    fn pop(&mut self) {
        if self.len != 0 {
            self.len -= 1;
            self.bytes[self.len] = 0;
        }
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        for byte in &mut self.bytes {
            // Keep this wipe even when the buffer is dropped immediately.
            unsafe { std::ptr::write_volatile(byte, 0); }
        }
    }
}

type Result<T> = std::result::Result<T, &'static str>;

fn background<T: Send + 'static>(job: impl FnOnce() -> Result<T> + Send + 'static) -> Receiver<Result<T>> {
    let (send, receive) = mpsc::channel();
    let _ = thread::Builder::new().name("wifi".into()).spawn(move || {
        let _ = send.send(job());
    });
    receive
}

fn ready<T>(receive: &Receiver<Result<T>>) -> Option<Result<T>> {
    match receive.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Disconnected) => Some(Err("Wi-Fi worker unavailable")),
        Err(TryRecvError::Empty) => None,
    }
}

type SavedUpdate = (Result<&'static str>, Result<Vec<SavedNetwork>>);

enum Page {
    List,
    Password(Password),
    Connect(Receiver<Result<Connection>>),
    Failed,
    Disconnect,
    Disconnecting(Receiver<Result<&'static str>>),
    SavedLoad(Receiver<Result<Vec<SavedNetwork>>>),
    Saved,
    Profile,
    Forget,
    SavedWork(Receiver<Result<SavedUpdate>>),
}

pub struct Wifi {
    demo: bool,
    page: Page,
    networks: Vec<Network>,
    pending_scan: Option<Receiver<Result<Vec<Network>>>>,
    selected: usize,
    saved: Vec<SavedNetwork>,
    saved_index: usize,
    action: usize,
    notice: &'static str,
    demo_attempts: usize,
}

// Layout metadata for the pixel renderer. ANSI keeps the compact text rows.
#[derive(Clone, Copy)]
pub enum Layout {
    Compact,
    List { first: usize, count: usize, pinned: usize, label_columns: usize },
    Menu { lead: usize },
}

pub struct View {
    pub layout: Layout,
    pub title: &'static str,
    pub rows: Vec<(String, bool)>,
    pub notice: &'static str,
    pub actions: Vec<(&'static str, &'static str)>,
    pub movement: bool,
}

impl Wifi {
    pub fn new(demo: bool) -> Self {
        let (networks, saved) = if demo { fixture() } else { (Vec::new(), Vec::new()) };
        let selected = networks.len();
        Self { demo, page: Page::List, networks, pending_scan: None, selected, saved,
               saved_index: 0, action: 0, notice: "", demo_attempts: 0 }
    }

    pub fn scan(&mut self) {
        self.page = Page::List;
        self.notice = "";
        if !self.demo && self.pending_scan.is_none() {
            self.networks.clear();
            self.pending_scan = Some(background(crate::network_manager::scan));
        }
        // Keep focus on Saved Networks even if a scan completes just before Enter.
        self.selected = self.networks.len();
    }

    pub fn busy(&self) -> bool {
        self.pending_scan.is_some() || matches!(self.page, Page::Connect(_) | Page::Disconnecting(_) |
                                                Page::SavedLoad(_) | Page::SavedWork(_))
    }
    pub fn typing(&self) -> bool { matches!(self.page, Page::Password(_)) }

    pub fn conceal(&mut self) {
        self.page = match self.page {
            Page::Password(_) | Page::Disconnect => Page::List,
            Page::Forget => Page::Profile,
            _ => return,
        };
        self.notice = "";
    }

    pub fn poll(&mut self) {
        if let Some(result) = self.pending_scan.as_ref().and_then(ready) {
            self.pending_scan = None;
            let notice = match result {
                Ok(networks) => { self.networks = networks; "" }
                Err(message) => message,
            };
            self.selected = self.networks.len();
            if matches!(self.page, Page::List) { self.notice = notice; }
        }
        match &self.page {
            Page::Connect(receive) => if let Some(result) = ready(receive) {
                self.finish(result);
            },
            Page::Disconnecting(receive) => if let Some(result) = ready(receive) {
                self.finish_disconnect(result);
            },
            Page::SavedLoad(receive) => if let Some(result) = ready(receive) {
                self.replace_saved(result);
                self.page = Page::Saved;
            },
            Page::SavedWork(receive) => if let Some(result) = ready(receive) {
                self.page = Page::Saved;
                self.notice = match result {
                    Ok((operation, profiles)) => {
                        let load_error = self.replace_saved(profiles);
                        match operation {
                            Ok(message) if load_error.is_none() => message,
                            Ok(_) => "Action completed. Refresh saved networks.",
                            Err(message) => message,
                        }
                    }
                    Err(message) => message,
                };
            },
            _ => {}
        }
    }

    fn finish(&mut self, result: Result<Connection>) {
        self.notice = match result {
            Ok(connection) => {
                let device = self.networks[self.selected].device.clone();
                for network in &mut self.networks {
                    if network.device == device { network.active = None; }
                }
                let network = &mut self.networks[self.selected];
                network.active = Some(connection.active);
                network.profile = connection.saved;
                self.page = Page::List;
                connection.message
            }
            Err(message) => { self.page = Page::Failed; message }
        };
    }

    fn choose(&mut self) {
        let Some(network) = self.networks.get(self.selected) else { self.open_saved(); return; };
        if network.active.is_some() {
            self.page = Page::Disconnect;
            self.notice = "";
        } else if network.ambiguous {
            self.notice = "Multiple matching saved profiles";
        } else if network.profile.is_some() || network.security == Security::Open {
            self.connect(None);
        } else if network.security != Security::Other {
            self.page = Page::Password(Password::default());
            self.notice = "";
        } else {
            self.notice = "This network needs a saved profile";
        }
    }

    fn connect(&mut self, password: Option<Password>) {
        self.notice = "";
        if self.demo {
            let result = if password.is_some() && self.demo_attempts == 0 {
                self.demo_attempts += 1;
                Err("Connection failed")
            } else {
                let network = &self.networks[self.selected];
                let uuid = network.profile.clone().unwrap_or_else(|| demo_uuid(self.selected + 10));
                let saved = if password.is_some() && network.profile.is_none() {
                    self.saved.push(demo_profile(uuid.clone(), network.label(), true, true));
                    Some(uuid.clone())
                } else { network.profile.clone() };
                Ok(Connection { active: demo_active(uuid), message: "Connected", saved })
            };
            self.finish(result);
        } else {
            let network = self.networks[self.selected].clone();
            self.page = Page::Connect(background(move || crate::network_manager::connect(network, password)));
        }
    }

    fn disconnect(&mut self) {
        if self.demo { self.finish_disconnect(Ok("Disconnected")); return; }
        let network = self.networks[self.selected].clone();
        self.page = Page::Disconnecting(background(move || crate::network_manager::disconnect(network)));
    }

    fn finish_disconnect(&mut self, result: Result<&'static str>) {
        self.page = Page::List;
        self.notice = match result {
            Ok(message) => {
                if self.networks[self.selected].bssid.is_empty() {
                    self.networks.remove(self.selected);
                } else {
                    self.networks[self.selected].active = None;
                }
                message
            }
            Err(message) => message,
        };
    }

    fn open_saved(&mut self) {
        self.notice = "";
        if self.demo {
            for profile in &mut self.saved {
                profile.active = self.networks.iter().any(|network| network.active.as_ref()
                    .is_some_and(|active| active.uuid == profile.uuid));
            }
            self.page = Page::Saved;
        } else {
            self.page = Page::SavedLoad(background(crate::network_manager::saved_networks));
        }
    }

    fn replace_saved(&mut self, result: Result<Vec<SavedNetwork>>) -> Option<&'static str> {
        let selected = self.saved.get(self.saved_index).map(|profile| profile.uuid.clone());
        self.saved = match result {
            Ok(profiles) => profiles,
            Err(message) => {
                self.saved.clear();
                self.saved_index = 0;
                self.notice = message;
                return Some(message);
            }
        };
        self.saved_index = self.saved.iter().position(|row| Some(&row.uuid) == selected.as_ref())
            .unwrap_or_else(|| self.saved_index.min(self.saved.len().saturating_sub(1)));
        None
    }

    fn manage_saved(&mut self, action: SavedAction) {
        let selected = self.saved[self.saved_index].clone();
        self.notice = "";
        if self.demo {
            self.notice = match action {
                SavedAction::Join if selected.active => "Profile is already in use",
                SavedAction::Join => {
                    if let Some(index) = self.networks.iter().position(|row| row.profile.as_ref() == Some(&selected.uuid)) {
                        for row in &mut self.networks { row.active = None; }
                        self.networks[index].active = Some(demo_active(selected.uuid));
                        "Connected"
                    } else { "Network is out of range or Wi-Fi is off" }
                }
                SavedAction::Toggle => {
                    self.saved[self.saved_index].autojoin = !selected.autojoin;
                    if selected.autojoin { "Auto-join off" } else { "Auto-join on" }
                }
                SavedAction::Forget => {
                    for row in &mut self.networks {
                        if row.profile.as_ref() == Some(&selected.uuid) { row.profile = None; }
                        if row.active.as_ref().is_some_and(|active| active.uuid == selected.uuid) {
                            row.active = None;
                        }
                    }
                    self.saved.remove(self.saved_index);
                    self.saved_index = self.saved_index.min(self.saved.len().saturating_sub(1));
                    "Forgot saved profile"
                }
            };
            let notice = self.notice;
            self.open_saved();
            self.notice = notice;
        } else {
            self.page = Page::SavedWork(background(move || {
                let result = crate::network_manager::manage_saved(selected, action);
                Ok((result, crate::network_manager::saved_networks()))
            }));
        }
    }

    // Returns false when Back should return to Settings.
    pub fn interact(&mut self, key: Key) -> bool {
        match &mut self.page {
            Page::Connect(_) | Page::Disconnecting(_) | Page::SavedWork(_) => {}
            Page::SavedLoad(_) => if key == Key::Back { self.page = Page::List; },
            Page::Disconnect => match key {
                Key::Enter => self.disconnect(),
                Key::Back => self.page = Page::List,
                _ => {}
            },
            Page::Saved => match key {
                Key::Back => self.scan(),
                Key::Tab => self.open_saved(),
                Key::Enter | Key::Right if !self.saved.is_empty() => {
                    self.action = self.saved[self.saved_index].first_action();
                    self.notice = "";
                    self.page = Page::Profile;
                }
                Key::Up | Key::Down if !self.saved.is_empty() => {
                    move_selection(&mut self.saved_index, key, self.saved.len());
                    self.notice = "";
                }
                _ => {}
            },
            Page::Profile => match key {
                Key::Back => { self.page = Page::Saved; self.notice = ""; }
                Key::Up | Key::Down => {
                    let first = self.saved[self.saved_index].first_action();
                    let mut index = self.action - first;
                    move_selection(&mut index, key, 3 - first);
                    self.action = first + index;
                }
                Key::Enter | Key::Right => match self.action {
                    0 => self.manage_saved(SavedAction::Join),
                    1 => self.manage_saved(SavedAction::Toggle),
                    _ => self.page = Page::Forget,
                },
                _ => {}
            },
            Page::Forget => match key {
                Key::Enter => self.manage_saved(SavedAction::Forget),
                Key::Back => { self.page = Page::Profile; self.notice = ""; }
                _ => {}
            },
            Page::Password(password) => {
                match key {
                    Key::Byte(byte @ 32..=126) => { password.push(byte); self.notice = ""; }
                    Key::Byte(8 | 127) => { password.pop(); self.notice = ""; }
                    Key::Enter if password.valid(self.networks[self.selected].security) => {
                        let password = std::mem::take(password);
                        self.connect(Some(password));
                    }
                    Key::Enter => {
                        self.notice = if self.networks[self.selected].security == Security::Psk {
                            "Use 8-63 characters or 64 hex digits"
                        } else { "Use 1-63 characters" };
                    }
                    Key::Back => self.conceal(),
                    _ => {}
                }
            }
            Page::Failed => match key {
                Key::Enter => self.choose(),
                Key::Back => { self.page = Page::List; self.notice = ""; }
                _ => {}
            },
            Page::List => match key {
                Key::Back => return false,
                Key::Tab => self.scan(),
                Key::Enter | Key::Right => self.choose(),
                Key::Up | Key::Down if !self.networks.is_empty() => {
                    self.notice = "";
                    move_selection(&mut self.selected, key, self.networks.len() + 1);
                }
                _ => {}
            },
        }
        true
    }

    pub fn view(&self, width: usize, height: usize) -> View {
        let mut view = View { title: "Wi-Fi", rows: Vec::new(), notice: self.notice, actions: Vec::new(),
                              movement: false, layout: Layout::Compact };
        let selected = || self.networks[self.selected].label();
        match &self.page {
            Page::Connect(_) => {
                view.rows = vec![(selected(), false), ("Connecting...".into(), false)];
            }
            Page::Password(password) => {
                let mask = "*".repeat(password.len.min(width.saturating_sub(3)));
                let prefix = if mask.len() < password.len { "..." } else { "" };
                view.rows = vec![(selected(), false), ("Wi-Fi password".into(), false), (format!("{prefix}{mask}"), true)];
                view.actions = vec![("Enter", "Connect"), ("Esc", "Cancel")];
            }
            Page::Failed => {
                view.rows.push((selected(), false));
                view.actions = vec![("Enter", "Retry"), ("Esc", "Cancel")];
            }
            Page::Disconnect => {
                view.rows.push(("Disconnect from".into(), false));
                append_name(&mut view.rows, &selected(), width);
                view.actions = vec![("Enter", "Disconnect"), ("Esc", "Cancel")];
            }
            Page::Disconnecting(_) => {
                view.rows = vec![(selected(), false), ("Disconnecting...".into(), false)];
            }
            Page::SavedLoad(_) | Page::SavedWork(_) => {
                view.title = "Saved Networks";
                if matches!(self.page, Page::SavedLoad(_)) {
                    view.rows.push(("Loading saved profiles...".into(), false));
                    view.actions.push(("Esc", "Back"));
                } else {
                    view.rows.push(("Updating saved profile...".into(), false));
                }
            }
            Page::Saved => {
                view.title = "Saved Networks";
                let start = self.saved_index.saturating_sub(height - 1);
                let columns = width - 16;
                view.layout = Layout::List { first: start, count: self.saved.len(), pinned: 0, label_columns: columns };
                for (i, profile) in self.saved.iter().enumerate().skip(start).take(height) {
                    let mut name = profile.label();
                    name.truncate(columns);
                    if self.saved.iter().enumerate().any(|(j, other)| j != i &&
                        other.label().chars().take(columns).eq(name.chars())) {
                        let id = printable(profile.uuid.as_bytes());
                        let suffix = &id[id.len().saturating_sub(6)..];
                        name.truncate(columns - suffix.len() - 1);
                        name.push(' ');
                        name.push_str(suffix);
                    }
                    let label = format!("{name:<columns$} {:>6} Auto {:>3}", profile.status(), profile.autojoin());
                    view.rows.push((label, self.saved_index == i));
                }
                if self.saved.is_empty() && view.notice.is_empty() {
                    view.rows.push(("No saved Wi-Fi profiles".into(), false));
                }
                if !self.saved.is_empty() {
                    view.movement = true;
                    view.actions.push(("Enter", "Open"));
                }
                view.actions.extend([("Tab", "Sync"), ("Esc", "Back")]);
            }
            Page::Profile | Page::Forget => {
                view.title = "Saved Networks";
                let profile = &self.saved[self.saved_index];
                if matches!(self.page, Page::Forget) {
                    view.rows.push(("Forget saved profile?".into(), false));
                }
                append_name(&mut view.rows, &profile.label(), width);
                view.rows.push((printable(profile.uuid.as_bytes()), false));
                if matches!(self.page, Page::Forget) {
                    if profile.active { view.rows.push(("Forgetting may disconnect Wi-Fi".into(), false)); }
                    view.actions = vec![("Enter", "Forget"), ("Esc", "Cancel")];
                } else {
                    view.layout = Layout::Menu { lead: view.rows.len() };
                    let connect = if profile.active { "Connected" } else if profile.available { "Connect" } else { "Connect unavailable" };
                    for (i, action) in [connect.into(), format!("Auto-join {}", profile.autojoin()), "Forget".into()].into_iter().enumerate() {
                        view.rows.push((action, self.action == i));
                    }
                    view.movement = true;
                    view.actions = vec![("Enter", "Open"), ("Esc", "Back")];
                }
            }
            Page::List => {
                let saved_selected = self.selected == self.networks.len();
                view.rows.push(("Saved Networks".into(), saved_selected));
                let slots = height - 1;
                let start = if saved_selected { 0 } else { self.selected.saturating_sub(slots - 1) };
                view.layout = Layout::List { first: start, count: self.networks.len(), pinned: 1, label_columns: width - 12 };
                for (i, network) in self.networks.iter().enumerate().skip(start).take(slots) {
                    let mut label = network.label();
                    label.truncate(width - 14);
                    let detail = format!("{:>6} {:>3}%", network.kind(), network.strength);
                    view.rows.push((format!("{label:<columns$} {detail}", columns = width - 12), self.selected == i));
                }
                if self.pending_scan.is_some() {
                    view.rows.push(("Scanning for nearby networks...".into(), false));
                } else if self.networks.is_empty() && view.notice.is_empty() {
                    view.rows.push(("No nearby networks".into(), false));
                }
                view.movement = !self.networks.is_empty();
                view.actions = vec![("Enter", "Open"), ("Tab", "Scan"), ("Esc", "Back")];
            }
        }
        view
    }
}

fn move_selection(index: &mut usize, key: Key, count: usize) {
    *index = (*index + if key == Key::Down { 1 } else { count - 1 }) % count;
}

fn append_name(rows: &mut Vec<(String, bool)>, label: &str, width: usize) {
    if label.is_empty() { rows.push(("(unnamed)".into(), false)); }
    for (i, chunk) in label.as_bytes().chunks(width).take(3).enumerate() {
        let mut line = printable(chunk);
        if i == 2 && label.len() > width * 3 {
            line.truncate(width - 3);
            line.push_str("...");
        }
        rows.push((line, false));
    }
}

fn demo_uuid(i: usize) -> String { format!("00000000-0000-4000-8000-{i:012}") }

fn demo_active(uuid: String) -> Active {
    Active { uuid, owner: "demo".into(), path: "demo".into() }
}

fn demo_profile(uuid: String, name: String, autojoin: bool, available: bool) -> SavedNetwork {
    SavedNetwork { uuid, name, autojoin, available, active: false, version: 1,
                   path: "demo".into(), owner: "demo".into() }
}

fn fixture() -> (Vec<Network>, Vec<SavedNetwork>) {
    let mut saved = Vec::new();
    let networks = [("Guest: Loft", Security::Open, 91, false, false),
                    ("Workshop", Security::Psk, 78, false, false),
                    ("Home", Security::Psk, 71, true, true),
                    ("Saved network", Security::Sae, 63, false, true),
                    ("Campus", Security::Other, 52, false, false)]
        .into_iter().enumerate().map(|(i, (name, security, strength, connected, has_profile))| {
            let profile = has_profile.then(|| demo_uuid(i));
            if let Some(uuid) = &profile { saved.push(demo_profile(uuid.clone(), name.into(), true, true)); }
            Network {
                ssid: name.as_bytes().to_vec(), security, strength, profile,
                active: connected.then(|| demo_active(demo_uuid(i))),
                ambiguous: false, device: "demo".into(), bssid: "demo".into(),
            }
        }).collect();
    saved.push(demo_profile(demo_uuid(5), "Travel Wi-Fi".into(), false, false));
    (networks, saved)
}
