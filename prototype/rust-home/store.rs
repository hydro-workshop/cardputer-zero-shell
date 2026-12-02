use crate::{Key, app::{App, Event, Pane}};
use std::time::{Duration, Instant};

pub struct Details {
    pub name: String,
    pub versions: [String; 2],
    pub description: [String; 5],
    pub notice: String,
    pub command: String,
    pub action: Option<&'static str>,
}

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
    pub catalogue: bool,
    pub details: Option<Details>,
}

impl View {
    fn message(heading: &str) -> Self {
        Self { first: 0, count: 0, heading: heading.into(), detail: Default::default(), rows: Vec::new(), catalogue: false, details: None }
    }

    fn parse(packet: &str, width: usize, visible: usize) -> Option<Self> {
        let mut lines = packet.split('\n');
        let first_line = lines.next()?;
        if let Some(stage) = first_line.strip_prefix("A ") {
            let action = match stage { "0" => None, "1" => Some("Stage"), "2" => Some("Install"), _ => return None };
            let name = lines.next()?;
            if name.is_empty() || name.len() > 32 { return None; }
            let mut read = || {
                let line = lines.next()?;
                (line.len() <= width).then(|| line.to_owned())
            };
            let versions = [read()?, read()?];
            let description = [read()?, read()?, read()?, read()?, read()?];
            let notice = read()?;
            let command = lines.next()?;
            if command.len() > 39 || lines.next().is_some() { return None; }
            let mut view = Self::message("");
            view.details = Some(Details { name: name.into(), versions, description, notice,
                                          command: command.into(), action });
            return Some(view);
        }
        let mut header = first_line.split(' ');
        let catalogue = match header.next()? { "L" => true, "S" => false, _ => return None };
        let first: usize = header.next()?.parse().ok()?;
        let count: usize = header.next()?.parse().ok()?;
        if first > count.saturating_sub(visible) || count > 3 || header.next().is_some() { return None; }
        let mut read = || {
            let line = lines.next()?;
            (line.len() <= width).then(|| line.to_owned())
        };
        let heading = read()?;
        let detail = if catalogue { Default::default() } else { [read()?, read()?] };
        let mut rows = Vec::new();
        for row in lines {
            if row.is_empty() || rows.len() >= visible { return None; }
            let selected = match row.as_bytes()[0] { b'0' => false, b'1' => true, _ => return None };
            let (label, status) = if catalogue {
                if row.len() > 33 { return None; }
                (&row[1..], "")
            } else {
                if row.len() > width + 2 { return None; }
                let (label, status) = row[1..].rsplit_once('|')?;
                if !matches!(status, "Available" | "Update" | "Installed" | "Incompatible") { return None; }
                (label, status)
            };
            if label.is_empty() { return None; }
            rows.push(Row { selected, label: label.into(), status: status.into() });
        }
        if rows.len() != (count - first).min(visible) || rows.iter().filter(|r| r.selected).count() > 1 {
            return None;
        }
        Some(Self { first, count, heading, detail, rows, catalogue, details: None })
    }
    pub fn active_name(&self) -> Option<(Option<usize>, &str)> {
        if let Some(details) = &self.details { return Some((None, &details.name)); }
        if !self.catalogue { return None; }
        self.rows.iter().enumerate().find(|(_, row)| row.selected)
            .map(|(i, row)| (Some(self.first + i), row.label.as_str()))
    }

    pub fn enhanced(&self) -> bool { self.catalogue || self.details.is_some() }
}

pub struct Store {
    pane: Option<Pane>,
    pub view: View,
    size: (usize, usize),
    name_since: Instant,
}

impl Store {
    pub fn open() -> Self {
        match Pane::open(App::Store) {
            Ok(pane) => Self { pane: Some(pane), view: View::message("Opening Store"), size: (0, 0), name_since: Instant::now() },
            Err(error) => Self { pane: None, view: View::message(error), size: (0, 0), name_since: Instant::now() },
        }
    }

    pub fn fd(&self) -> i32 { self.pane.as_ref().map_or(-1, Pane::fd) }
    pub fn deadline(&self) -> Option<Instant> { self.pane.as_ref().and_then(Pane::deadline) }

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
        if self.size == (0, 0) {
            self.send(b"C store-details");
            if crate::updates::user_helper() { self.send(b"C user-updates"); }
        }
        self.size = (width, rows);
        self.name_since = Instant::now();
        self.send(format!("V {width} {rows}").as_bytes());
    }

    pub fn interact(&mut self, key: Key) {
        let packet = match key {
            Key::Up => b"K u",
            Key::Down => b"K d",
            Key::Right if self.view.enhanced() => b"K o",
            Key::Enter | Key::Right => b"K e",
            Key::Back => b"K b",
            Key::Byte(b'r') => b"K r",
            _ => return,
        };
        self.send(packet);
    }

    pub fn marquee(&self, now: Instant, travel: u16) -> (u16, Option<Instant>) {
        if travel == 0 { return (0, None); }
        const PAUSE: u64 = 650;
        const STEP_MS: u64 = 40;
        const PIXELS: u64 = 2;
        let travel = u64::from(travel);
        let steps = travel.div_ceil(PIXELS);
        // The first position change follows the full start pause. The
        // turnaround also sleeps until there is a different frame to draw.
        let leg = PAUSE + (steps - 1) * STEP_MS;
        let cycle = leg * 2;
        let elapsed = now.saturating_duration_since(self.name_since).as_millis() as u64;
        let phase = elapsed % leg;
        let (distance, next) = if phase < PAUSE {
            (0, PAUSE)
        } else {
            let step = (phase - PAUSE) / STEP_MS + 1;
            (step * PIXELS, PAUSE + step * STEP_MS)
        };
        let distance = distance.min(travel);
        let offset = if elapsed % cycle < leg { distance } else { travel - distance };
        let deadline = self.name_since + Duration::from_millis(elapsed - phase + next);
        (offset as u16, Some(deadline))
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
                            if self.view.active_name() != view.active_name() {
                                self.name_since = Instant::now();
                            }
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
