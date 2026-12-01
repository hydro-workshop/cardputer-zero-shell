use crate::{Key, app::{App, Event, Pane}};

pub struct Row {
    pub selected: bool,
    pub label: String,
    pub status: String,
}

pub struct View {
    pub first: usize,
    pub count: usize,
    pub heading: String,
    pub detail: [String; 2],
    pub rows: Vec<Row>,
}

impl View {
    fn message(heading: &str) -> Self {
        Self { first: 0, count: 0, heading: heading.into(), detail: Default::default(), rows: Vec::new() }
    }

    fn parse(packet: &str, width: usize, visible: usize) -> Option<Self> {
        let mut lines = packet.split('\n');
        let mut header = lines.next()?.split(' ');
        if header.next()? != "S" { return None; }
        let first: usize = header.next()?.parse().ok()?;
        let count: usize = header.next()?.parse().ok()?;
        if first > count.saturating_sub(visible) || count > 3 || header.next().is_some() { return None; }
        let mut read = || {
            let line = lines.next()?;
            (line.len() <= width).then(|| line.to_owned())
        };
        let heading = read()?;
        let detail = [read()?, read()?];
        let mut rows = Vec::new();
        for row in lines {
            if row.len() < 3 || row.len() > width + 2 || rows.len() >= visible { return None; }
            let selected = match row.as_bytes()[0] { b'0' => false, b'1' => true, _ => return None };
            let (label, status) = row[1..].rsplit_once('|')?;
            if label.is_empty() || !matches!(status, "Available" | "Update" | "Installed" | "Incompatible") {
                return None;
            }
            rows.push(Row { selected, label: label.into(), status: status.into() });
        }
        if rows.len() != (count - first).min(visible) || rows.iter().filter(|r| r.selected).count() > 1 {
            return None;
        }
        Some(Self { first, count, heading, detail, rows })
    }
}

pub struct Store {
    pane: Option<Pane>,
    pub view: View,
    size: (usize, usize),
}

impl Store {
    pub fn open() -> Self {
        match Pane::open(App::Store) {
            Ok(pane) => Self { pane: Some(pane), view: View::message("Opening Store"), size: (0, 0) },
            Err(error) => Self { pane: None, view: View::message(error), size: (0, 0) },
        }
    }

    pub fn fd(&self) -> i32 { self.pane.as_ref().map_or(-1, Pane::fd) }
    pub fn deadline(&self) -> Option<std::time::Instant> { self.pane.as_ref().and_then(Pane::deadline) }

    fn send(&mut self, packet: &[u8]) {
        if let Some(pane) = &mut self.pane {
            if let Err(error) = pane.send(packet) { self.failed(error); }
        }
    }

    fn failed(&mut self, error: &str) {
        self.pane = None;
        self.view = View::message(error);
    }

    pub fn viewport(&mut self, width: usize, rows: usize) {
        if (width, rows) == self.size { return; }
        self.size = (width, rows);
        self.send(format!("V {width} {rows}").as_bytes());
    }

    pub fn interact(&mut self, key: Key) {
        let packet = match key {
            Key::Up => b"K u",
            Key::Down => b"K d",
            Key::Enter | Key::Right => b"K e",
            Key::Byte(b'r') => b"K r",
            _ => return,
        };
        self.send(packet);
    }

    pub fn pump(&mut self) -> bool {
        if let Some(pane) = &mut self.pane {
            for _ in 0..8 {
                match pane.receive(0) {
                    Ok(Event::Waiting) => break,
                    Ok(Event::Exit) => return false,
                    Ok(Event::Packet(packet)) => {
                        // A render generated before a resize may still be queued.
                        if let Some(view) = View::parse(&packet, self.size.0, self.size.1) {
                            self.view = view;
                        }
                    }
                    Err(error) => {
                        self.failed(error);
                        break;
                    }
                }
            }
        }
        true
    }
}
