//! Renderer-facing state for the external PTY emulator.
use crate::app::{App, Event, Pane};
use std::time::Instant;

pub struct View {
    pub lines: Vec<String>,
    pub cursor: Option<(usize, usize)>,
    pub offset: usize,
    pub message: &'static str,
}

impl View {
    fn message(message: &'static str) -> Self {
        Self { lines: Vec::new(), cursor: None, offset: 0, message }
    }

    fn parse(packet: &str) -> Option<Self> {
        let (header, lines) = packet.strip_suffix('\n')?.split_once('\n')?;
        let mut geometry = header.strip_prefix("T ")?.split(' ');
        let row: isize = geometry.next()?.parse().ok()?;
        let col: isize = geometry.next()?.parse().ok()?;
        let offset: usize = geometry.next()?.parse().ok()?;
        let lines: Vec<_> = lines.split('\n').collect();
        if geometry.next().is_some() || offset > 96 || lines.len() > 16 ||
            lines[0].is_empty() || lines[0].len() > 64 || lines.iter().any(|line| line.len() != lines[0].len()) {
            return None;
        }
        let cursor = match (row, col) {
            (-1, -1) => None,
            (y, x) if y >= 0 && x >= 0 && y < lines.len() as isize && x < lines[0].len() as isize =>
                Some((y as usize, x as usize)),
            _ => return None,
        };
        Some(Self { lines: lines.into_iter().map(str::to_owned).collect(), cursor, offset, message: "" })
    }
}

pub struct Terminal { pane: Option<Pane>, dims: Option<(usize, usize)>, pub view: View }
impl Terminal {
    pub fn open(demo: bool) -> Self {
        let result = if demo && !cfg!(cz_test) { Err("Terminal is unavailable in demo mode") }
                     else { Pane::open(App::Terminal) };
        let message = result.as_ref().err().copied().unwrap_or("Starting terminal...");
        Self { pane: result.ok(), dims: None, view: View::message(message) }
    }

    pub fn fd(&self) -> i32 { self.pane.as_ref().map_or(-1, Pane::fd) }
    pub fn deadline(&self) -> Option<Instant> { self.pane.as_ref().and_then(Pane::deadline) }

    fn fail(&mut self, message: &'static str) {
        self.pane = None;
        self.view = View::message(message);
    }

    fn send(&mut self, data: &[u8]) {
        if let Some(pane) = &mut self.pane {
            if let Err(error) = pane.send(data) { self.fail(error); }
        }
    }

    pub fn viewport(&mut self, size: (usize, usize), pixels: bool) {
        let (cols, rows) = if pixels { (52, 15) }
            else if size.0 >= 40 && size.1 >= 14 { (size.0.min(64), (size.1 - 4).min(16)) }
            else { return; };
        if self.dims != Some((cols, rows)) {
            self.dims = Some((cols, rows));
            self.send(format!("V {cols} {rows}").as_bytes());
        }
    }

    pub fn input(&mut self, input: &[u8]) {
        if self.dims.is_none() { return; } // The app opens the PTY on its first viewport.
        for bytes in input.split_inclusive(|byte| matches!(byte, 0x1c | 0x1f)) {
            let mut packet = Vec::with_capacity(bytes.len() + 1);
            packet.push(b'I');
            let scroll = bytes.last().filter(|byte| matches!(byte, 0x1c | 0x1f));
            packet.extend_from_slice(&bytes[..bytes.len() - usize::from(scroll.is_some())]);
            if packet.len() > 1 { self.send(&packet); }
            if let Some(scroll) = scroll { self.send(if *scroll == 0x1f { b"S+" } else { b"S-" }); }
        }
    }

    pub fn pump(&mut self) -> bool {
        for _ in 0..12 {
            let Some(pane) = &mut self.pane else { break; };
            match pane.receive(0) {
                Ok(Event::Packet(data)) => match View::parse(&data) {
                    Some(view) => self.view = view,
                    None => self.fail("Invalid Terminal frame"),
                },
                Ok(Event::Exit) => return false,
                Ok(Event::Waiting) => break,
                Err(error) => self.fail(error),
            }
        }
        true
    }
}
