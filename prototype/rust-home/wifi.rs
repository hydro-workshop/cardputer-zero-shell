use crate::Key;
use std::{sync::mpsc::{self, Receiver, TryRecvError}, thread};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Security { Open, Psk, Sae, Other }

#[derive(Clone)]
pub struct Network {
    pub ssid: Vec<u8>,
    pub device: String,
    pub bssid: String,
    pub security: Security,
    pub strength: u8,
    pub connected: bool,
    pub profile: Option<String>,
    pub ambiguous: bool,
}

impl Network {
    fn label(&self) -> String {
        self.ssid.iter().map(|&byte| if (32..=126).contains(&byte) { char::from(byte) } else { '?' }).collect()
    }

    fn kind(&self) -> &'static str {
        if self.connected { return "On"; }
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

enum Page {
    List,
    Scan(Receiver<Result<Vec<Network>>>),
    Password(Password),
    Connect(Receiver<Result<&'static str>>),
    Failed,
}

pub struct Wifi {
    demo: bool,
    page: Page,
    networks: Vec<Network>,
    selected: usize,
    notice: &'static str,
    demo_attempts: usize,
}

pub struct View {
    pub rows: Vec<(String, bool)>,
    pub notice: &'static str,
    pub actions: Vec<(&'static str, &'static str)>,
    pub movement: bool,
}

impl Wifi {
    pub fn new(demo: bool) -> Self {
        Self { demo, page: Page::List, networks: Vec::new(), selected: 0,
               notice: "", demo_attempts: 0 }
    }

    pub fn scan(&mut self) {
        if self.busy() { return; }
        self.notice = "";
        if self.demo {
            self.networks = fixture();
            self.selected = 0;
            self.page = Page::List;
        } else {
            self.page = Page::Scan(background(crate::network_manager::scan));
        }
    }

    pub fn busy(&self) -> bool { matches!(self.page, Page::Scan(_) | Page::Connect(_)) }
    pub fn typing(&self) -> bool { matches!(self.page, Page::Password(_)) }

    pub fn conceal(&mut self) {
        if self.typing() {
            self.page = Page::List;
            self.notice = "";
        }
    }

    pub fn poll(&mut self) {
        match &self.page {
            Page::Scan(receive) => if let Some(result) = ready(receive) {
                self.networks.clear();
                self.selected = 0;
                self.notice = match result {
                    Ok(networks) => { self.networks = networks; "" }
                    Err(message) => message,
                };
                self.page = Page::List;
            },
            Page::Connect(receive) => if let Some(result) = ready(receive) {
                self.finish(result);
            },
            _ => {}
        }
    }

    fn finish(&mut self, result: Result<&'static str>) {
        self.notice = match result {
            Ok(message) => {
                let device = self.networks[self.selected].device.clone();
                for network in &mut self.networks {
                    if network.device == device { network.connected = false; }
                }
                self.networks[self.selected].connected = true;
                self.page = Page::List;
                message
            }
            Err(message) => { self.page = Page::Failed; message }
        };
    }

    fn choose(&mut self) {
        let Some(network) = self.networks.get(self.selected) else { self.scan(); return; };
        if network.connected {
            self.page = Page::List;
            self.notice = "Already connected";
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
                if password.is_some() { self.networks[self.selected].profile = Some("demo".into()); }
                Ok("Connected")
            };
            self.finish(result);
        } else {
            let network = self.networks[self.selected].clone();
            self.page = Page::Connect(background(move || crate::network_manager::connect(network, password)));
        }
    }

    // Returns false when Back should return to Settings.
    pub fn interact(&mut self, key: Key) -> bool {
        match &mut self.page {
            Page::Scan(_) => return key != Key::Back,
            Page::Connect(_) => {}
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
                    let len = self.networks.len();
                    self.selected = (self.selected + if key == Key::Down { 1 } else { len - 1 }) % len;
                }
                _ => {}
            },
        }
        true
    }

    pub fn view(&self, width: usize, height: usize) -> View {
        let mut view = View { rows: Vec::new(), notice: self.notice, actions: Vec::new(), movement: false };
        let selected = || self.networks[self.selected].label();
        match &self.page {
            Page::Scan(_) => {
                view.rows.push(("Scanning for networks...".into(), false));
                view.actions.push(("Esc", "Back"));
            }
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
            Page::List if self.networks.is_empty() => {
                if view.notice.is_empty() { view.rows.push(("No visible networks".into(), false)); }
                view.actions = vec![("Tab", "Scan"), ("Esc", "Back")];
            }
            Page::List => {
                let start = self.selected.saturating_sub(height - 1);
                for (i, network) in self.networks.iter().enumerate().skip(start).take(height) {
                    let mut label = network.label();
                    label.truncate(width - 14);
                    let detail = format!("{:>6} {:>3}%", network.kind(), network.strength);
                    view.rows.push((format!("{label:<columns$} {detail}", columns = width - 12), self.selected == i));
                }
                view.movement = true;
                view.actions = vec![("Enter", "Open"), ("Tab", "Scan"), ("Esc", "Back")];
            }
        }
        view
    }
}

fn fixture() -> Vec<Network> {
    [("Guest: Loft", Security::Open, 91, false, false),
     ("Workshop", Security::Psk, 78, false, false),
     ("Home", Security::Psk, 71, true, true),
     ("Saved network", Security::Sae, 63, false, true),
     ("Campus", Security::Other, 52, false, false)]
        .into_iter().map(|(name, security, strength, connected, saved)| Network {
            ssid: name.as_bytes().to_vec(), security, strength, connected,
            profile: saved.then(|| "demo".into()), ambiguous: false,
            device: "demo".into(), bssid: String::new(),
        }).collect()
}
