use crate::{Key, linux::ClockZone, state::{app_label, viewport_start}};
use std::{collections::BTreeMap, process::{Command, Stdio}, sync::mpsc::{self, Receiver}, thread};

const UTC: &str = "UTC";

fn command(path: &str) -> Command {
    let mut cmd = Command::new(path);
    cmd.env_clear().env("PATH", "/usr/bin:/bin").env("SYSTEMD_COLORS", "0");
    for name in ["TERM", "DBUS_SYSTEM_BUS_ADDRESS"] {
        if let Some(value) = std::env::var_os(name) { cmd.env(name, value); }
    }
    cmd
}

pub fn set_command(zone: &str) -> Command {
    let mut cmd = command("/usr/bin/timedatectl");
    cmd.env("SYSTEMD_BUS_TIMEOUT", "2min").args(["--no-pager", "set-timezone", zone]).stderr(Stdio::piped());
    cmd
}

fn get(mut cmd: Command) -> Option<String> {
    let output = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8(output.stdout).ok()).flatten()
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.split('/').all(|part| {
        part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"_+-".contains(&b))
    })
}

fn words(id: &str) -> String { id.replace('_', " ") }

#[derive(Default)]
struct Catalog {
    current: Option<String>,
    regions: BTreeMap<String, Vec<String>>,
}
impl Catalog {
    fn new(current: Option<String>, zones: Option<String>) -> Self {
        let current = current.map(|id| id.trim().to_owned()).filter(|id| valid(id));
        let mut regions = BTreeMap::<String, Vec<String>>::new();
        for id in zones.iter().flat_map(|zones| zones.lines()).filter(|id| valid(id)) {
            let region = id.split_once('/').map_or("Other", |(region, _)| region);
            regions.entry(words(region)).or_default().push(id.to_owned());
        }
        for zones in regions.values_mut() {
            zones.sort_unstable();
            zones.dedup();
        }
        Self { current, regions }
    }

    fn load() -> Self {
        let mut property = command("/usr/bin/busctl");
        property.args(["--system", "--timeout=4s", "get-property", "org.freedesktop.timedate1",
                       "/org/freedesktop/timedate1", "org.freedesktop.timedate1", "Timezone"]);
        let current = get(property).and_then(|text| {
            text.trim().strip_prefix("s \"")?.strip_suffix('"').map(str::to_owned)
        });
        let mut list = command("/usr/bin/timedatectl");
        list.env("SYSTEMD_BUS_TIMEOUT", "4s").args(["--no-pager", "--no-ask-password", "list-timezones"]);
        Self::new(current, get(list))
    }
}

enum Page {
    Regions,
    Region(String),
    Search(String),
}

pub struct Timezone {
    demo: bool,
    catalog: Catalog,
    loading: Option<Receiver<Catalog>>,
    page: Page,
    focus: usize,
    region_focus: usize,
    search_origin: Option<(Page, usize)>,
    confirm: Option<String>,
    pending: Option<String>,
    pub clock: Option<ClockZone>,
    notice: &'static str,
}

impl Timezone {
    pub fn new(demo: bool) -> Self {
        Self { demo, catalog: Catalog::default(), loading: None, page: Page::Regions, focus: 0,
            region_focus: 0, search_origin: None, confirm: None, pending: None, clock: None, notice: "" }
    }

    pub fn open(&mut self) {
        self.page = Page::Regions;
        self.focus = 0;
        self.region_focus = 0;
        self.confirm = None;
        self.search_origin = None;
        self.notice = "";
        self.refresh();
    }

    fn refresh(&mut self) {
        if self.demo {
            let current = self.catalog.current.clone().or_else(|| Some(UTC.into()));
            self.catalog = Catalog::new(current, Some(
                "Africa/Cairo\nAmerica/New_York\nAmerica/Los_Angeles\nAsia/Karachi\nEurope/London\nUTC".into()));
        } else if self.loading.is_none() {
            let (send, receive) = mpsc::channel();
            if thread::Builder::new().spawn(move || { let _ = send.send(Catalog::load()); }).is_ok() {
                self.loading = Some(receive);
            } else { self.notice = "Could not load timezones"; }
        }
    }

    pub fn poll(&mut self) {
        let Some(loading) = &self.loading else { return; };
        match loading.try_recv() {
            Ok(catalog) => {
                if let Some(zone) = catalog.current.as_deref().and_then(ClockZone::new) {
                    self.clock = Some(zone);
                }
                self.catalog = catalog;
                self.notice = if self.catalog.regions.is_empty() { "Could not load timezones" } else { "" };
            }
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => self.notice = "Could not load timezones",
        }
        self.loading = None;
    }
    pub fn busy(&self) -> bool { self.loading.is_some() }

    fn ids(&self) -> Vec<&str> {
        match &self.page {
            Page::Regions => self.catalog.regions.keys().map(String::as_str).collect(),
            Page::Region(region) => self.catalog.regions.get(region).into_iter().flatten().map(String::as_str).collect(),
            Page::Search(query) => {
                if query.trim().is_empty() { return Vec::new(); }
                let normalized = |value: &str| words(value).replace('/', " ").to_ascii_lowercase();
                let query = normalized(query);
                self.catalog.regions.values().flatten().filter_map(|id| {
                    let name = normalized(id);
                    query.split_whitespace().all(|token| name.contains(token)).then_some(id.as_str())
                }).collect()
            }
        }
    }

    pub fn typing(&self) -> bool { matches!(self.page, Page::Search(_)) && self.confirm.is_none() }
    pub fn conceal(&mut self) { self.confirm = None; }

    pub fn interact(&mut self, key: Key) -> bool {
        if let Some(id) = self.confirm.take() {
            match key {
                Key::Enter => {
                    if self.demo { self.finish(&id, Outcome::Applied); } else { self.pending = Some(id); }
                }
                Key::Back => self.notice = "Change cancelled",
                _ => self.confirm = Some(id),
            }
            return true;
        }
        if key == Key::Back || key == Key::Left && !self.typing() {
            self.notice = "";
            if let Some((page, focus)) = self.search_origin.take() {
                self.page = page;
                self.focus = focus;
            } else if matches!(self.page, Page::Region(_)) {
                self.page = Page::Regions;
                self.focus = self.region_focus;
            } else { return false; }
            return true;
        }
        if self.busy() { return true; }
        if key == Key::Byte(b'/') && !self.typing() && !self.catalog.regions.is_empty() {
            let page = std::mem::replace(&mut self.page, Page::Search(String::new()));
            self.search_origin = Some((page, self.focus));
            self.focus = 0;
            self.notice = "";
            return true;
        }
        if let Page::Search(query) = &mut self.page {
            match key {
                Key::Byte(8 | 127) => {
                    query.pop();
                    self.focus = 0;
                    self.notice = "";
                }
                Key::Byte(byte @ b' '..=b'~') if query.len() < 40 => {
                    query.push(char::from(byte));
                    self.focus = 0;
                    self.notice = "";
                }
                _ => {}
            }
        }
        let ids = self.ids();
        if ids.is_empty() {
            if key == Key::Enter && self.catalog.regions.is_empty() { self.refresh(); }
            return true;
        }
        match key {
            Key::Up | Key::Down => {
                let step = if key == Key::Up { -1 } else { 1 };
                self.focus = (self.focus as isize + step).rem_euclid(ids.len() as isize) as usize;
                self.notice = "";
            }
            Key::Enter | Key::Right => {
                let id = ids[self.focus].to_owned();
                self.notice = "";
                if matches!(self.page, Page::Regions) {
                    self.region_focus = self.focus;
                    self.page = Page::Region(id);
                    self.focus = 0;
                } else if self.catalog.current.as_deref() == Some(&id) {
                    self.notice = "This is already the current timezone";
                } else { self.confirm = Some(id); }
            }
            _ => {}
        }
        true
    }

    pub fn applying(&self) -> bool { self.pending.is_some() }

    pub fn take_request(&mut self) -> Option<String> { self.pending.take() }

    pub fn finish(&mut self, id: &str, outcome: Outcome) {
        self.notice = match outcome {
            Outcome::Applied => {
                self.catalog.current = Some(id.into());
                self.clock = ClockZone::new(id);
                "Timezone changed"
            }
            Outcome::Cancelled => "Change cancelled",
            Outcome::Denied => "Authorization denied",
            Outcome::Error => "Could not set timezone",
        };
    }

    pub fn view(&self, width: usize, slots: usize) -> View {
        let short = |text: &str| app_label(text, width).into_owned();
        let current = short(&format!("Current: {}", self.catalog.current.as_deref().map(words)
            .unwrap_or_else(|| "Unavailable".into())));
        let (heading, empty, open, back) = match &self.page {
            Page::Regions => ("Browse regions".into(), "", "Open", "Back"),
            Page::Region(region) => (region.clone(), "", "Pick", "Back"),
            Page::Search(query) => (format!("Search: {query}_"), if query.trim().is_empty() {
                "Type a city or region"
            } else { "No matching timezones" }, "Pick", "Back"),
        };
        let ids = if self.confirm.is_some() || self.busy() { Vec::new() } else { self.ids() };
        let first = viewport_start(self.focus, ids.len(), 1, slots);
        let rows = ids.iter().enumerate().skip(first).take(slots).map(|(i, id)| {
            let active = !matches!(self.page, Page::Regions) && self.catalog.current.as_deref() == Some(id);
            let label = match &self.page {
                Page::Region(_) => id.split_once('/').map_or(*id, |(_, city)| city),
                _ => id,
            };
            let label = words(label);
            let label = app_label(&label, width - if active { 10 } else { 0 }).into_owned();
            (label, i == self.focus, active)
        }).collect();
        let actions = if self.confirm.is_some() { vec![("Enter", "Apply"), ("Esc", "Cancel")] }
            else if self.busy() { vec![("Esc", "Back")] }
            else if self.catalog.regions.is_empty() { vec![("Enter", "Retry"), ("Esc", "Back")] }
            else if self.typing() { vec![("Up/Dn", "Move"), ("Enter", open), ("Esc", back)] }
            else { vec![("Up/Dn", "Move"), ("Enter", open), ("/", "Find"), ("Esc", back)] };
        View { current, heading: short(&heading), rows, first, count: ids.len(), actions,
            notice: self.notice, message: if self.busy() { "Loading timezones..." } else { empty },
            confirm: self.confirm.as_deref().map(|id| short(&words(id))) }
    }
}

#[derive(PartialEq)]
pub enum Outcome { Applied, Cancelled, Denied, Error }

pub fn failure(stderr: &str) -> Outcome {
    // timedatectl prints the method error text in the C locale. Match only
    // known authorization diagnostics and keep arbitrary service output private.
    let message = stderr.to_ascii_lowercase();
    if message.contains("cancelled") || message.contains("canceled") { Outcome::Cancelled }
    else if ["access denied", "not authorized", "authentication", "interactive authorization", "permission denied"]
        .iter().any(|needle| message.contains(needle)) { Outcome::Denied }
    else { Outcome::Error }
}

pub struct View {
    pub current: String,
    pub heading: String,
    pub rows: Vec<(String, bool, bool)>,
    pub first: usize,
    pub count: usize,
    pub actions: Vec<(&'static str, &'static str)>,
    pub notice: &'static str,
    pub message: &'static str,
    pub confirm: Option<String>,
}
