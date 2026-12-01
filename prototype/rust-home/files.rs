//! Parse the Files app's display data. The browser state lives in its own process.
use crate::{app::{App, Event, Pane}, Key};

#[derive(Clone, Copy)]
pub enum Kind { Directory, File, Other }

impl Kind {
    pub fn label(self) -> &'static str {
        match self { Self::Directory => "Folder", Self::File => "File", Self::Other => "Other" }
    }
    pub fn marker(self) -> &'static str {
        match self { Self::Directory => "[+] ", Self::File => "    ", Self::Other => "[!] " }
    }
}

pub struct Row { pub name: String, pub kind: Kind, pub selected: bool }

pub enum Body {
    Directory { rows: Vec<Row>, first: usize, count: usize },
    Preview(Vec<String>),
}
impl Body {
    pub fn preview(&self) -> bool { matches!(self, Self::Preview(_)) }
}

pub struct View { pub location: String, pub body: Body, pub status: String }

fn parse(frame: &str) -> Option<View> {
    let mut lines = frame.strip_suffix('\n')?.split('\n');
    let kind = lines.next()?;
    let location = lines.next()?.to_owned();
    let status = lines.next()?.to_owned();
    let lines: Vec<_> = lines.collect();
    if location.len() > 64 || status.len() > 64 || lines.len() > 14 || lines.iter().any(|s| s.len() > 66) {
        return None;
    }
    let body = if kind == "P" { Body::Preview(lines.into_iter().map(str::to_owned).collect()) }
    else {
        let (first, count) = kind.strip_prefix("D ")?.split_once(' ')?;
        let (first, count): (usize, usize) = (first.parse().ok()?, count.parse().ok()?);
        let mut rows = Vec::new();
        for row in lines {
            if row.is_empty() && count == 0 { continue; }
            let selected = match row.as_bytes().first()? { b'0' => false, b'1' => true, _ => return None };
            let kind = match row.as_bytes().get(1)? {
                b'+' => Kind::Directory, b'f' => Kind::File, b'!' => Kind::Other, _ => return None,
            };
            rows.push(Row { name: row[2..].into(), kind, selected });
        }
        if count > 512 || first > count || rows.len() > count - first ||
            rows.iter().filter(|row| row.selected).count() != usize::from(count != 0) { return None; }
        Body::Directory { rows, first, count }
    };
    Some(View { location, body, status })
}

pub struct Files { pane: Option<Pane>, pub view: View }
impl Files {
    pub fn open() -> Self {
        let result = Pane::open(App::Files);
        let message = result.as_ref().err().copied().unwrap_or("Opening Files...");
        Self { pane: result.ok(), view: Self::empty(message) }
    }

    fn empty(message: &str) -> View {
        View { location: String::new(), body: Body::Directory { rows: Vec::new(), first: 0, count: 0 },
               status: message.into() }
    }

    fn failed(&mut self, message: &str) {
        self.pane = None;
        self.view = Self::empty(message);
    }

    pub fn fd(&self) -> i32 { self.pane.as_ref().map_or(-1, Pane::fd) }
    pub fn deadline(&self) -> Option<std::time::Instant> { self.pane.as_ref().and_then(Pane::deadline) }

    pub fn pump(&mut self, grace: u64) -> bool {
        let Some(pane) = &mut self.pane else { return true; };
        match pane.receive(grace) {
            Ok(Event::Packet(data)) => match parse(&data) {
                Some(frame) => self.view = frame,
                None => self.failed("Invalid Files frame"),
            },
            Ok(Event::Exit) => return false,
            Err(message) => self.failed(message),
            Ok(Event::Waiting) => {}
        }
        true
    }

    pub fn viewport(&mut self, dims: (usize, usize, usize, usize, usize)) {
        if let Some(pane) = &mut self.pane {
            if pane.geometry == Some(dims) { return; }
            if let Err(message) = pane.viewport(dims) { self.failed(message); }
            else { self.pump(60); }
        }
    }

    pub fn interact(&mut self, key: Key) -> bool {
        if key == Key::Back && !self.view.body.preview() { return false; }
        let packet = match key {
            Key::Up => b"K u", Key::Down => b"K d", Key::Left => b"K l",
            Key::Right => b"K r", Key::Enter => b"K e", Key::Back => b"K b",
            _ => return true,
        };
        if let Some(pane) = &mut self.pane {
            if let Err(message) = pane.send(packet) { self.failed(message); }
            else { return self.pump(50); }
        }
        true
    }
}
