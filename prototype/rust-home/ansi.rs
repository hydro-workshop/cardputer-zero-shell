use crate::{Config, Frame, Screen};
use std::{fmt::Write as _, io::{self, Write as _}};

const BASE: usize = 0;
const SELECTED: usize = 1;
const DIM: usize = 2;
type Row = Vec<(u8, usize)>;

struct Canvas { rows: Vec<Row>, w: usize, h: usize }
impl Canvas {
    fn text(&mut self, x: usize, y: usize, text: &str, style: usize) {
        if let Some(row) = self.rows.get_mut(y) {
            for (cell, byte) in row.iter_mut().skip(x).zip(text.bytes()) { *cell = (byte, style); }
        }
    }
    fn line(&mut self, x: usize, y: usize, width: usize) {
        self.text(x, y, &"-".repeat(width), DIM);
    }
    fn center(&mut self, y: usize, text: &str, style: usize) {
        self.text(self.w.saturating_sub(text.len()) / 2, y, text, style);
    }
    fn footer(&mut self, keys: &[(&str, &str)]) {
        self.line(0, self.h - 2, self.w);
        let mut x = 0;
        for &(key, meaning) in keys {
            self.text(x, self.h - 1, key, SELECTED);
            self.text(x + key.len() + 1, self.h - 1, meaning, BASE);
            x += key.len() + meaning.len() + 3;
        }
    }
    fn home(&mut self, cfg: &Config, f: &Frame<'_>) {
        let split = if cfg.visible { self.w * 5 / 8 } else { self.w };
        let menu = split - usize::from(cfg.visible);
        let body = self.h - 2;
        for (index, icon) in [
            ["+---+", "|>_ |", "+---+"], [" __  ", "/  \\_", "|___|"],
            [" /-\\ ", "| o |", " \\-/ "], ["-o---", "---o-", "-o---"],
        ].iter().enumerate() {
            let y = (body * index / 4 + body * (index + 1) / 4 - 1) / 2;
            let style = if index == f.selected {
                for row in &mut self.rows[y - 1..=y + 1] { row[..menu].fill((b' ', SELECTED)); }
                self.text(0, y, ">", SELECTED);
                SELECTED
            } else { BASE };
            for (row, glyph) in icon.iter().enumerate() { self.text(2, y + row - 1, glyph, style); }
            let label = &cfg.labels[index];
            self.text(9, y, &label[..label.len().min((menu - 9).max(1))], style);
        }
        if cfg.visible {
            for y in 0..body { self.text(split, y, "|", DIM); }
            let x = split + 2;
            let n = self.w - x;
            self.text(x, 0, if n >= 19 { "BATTERY" } else { "BAT" }, DIM);
            self.text(self.w - f.status.battery.len(), 0, &f.status.battery, BASE);
            let wifi = body * 4 / 9;
            let clock = body * 7 / 9;
            self.line(x, wifi - 1, n);
            self.text(x, wifi, "WI-FI", DIM);
            self.text(x, wifi + 1, &f.status.name(n), BASE);
            self.text(x, wifi + 2, &f.status.signal, DIM);
            self.line(x, clock - 1, n);
            self.text(x, clock, &f.clock, BASE);
            self.text(x, clock + 1, &f.date, DIM);
        }
        self.footer(&[(&cfg.movement(), "Move"), ("Enter", "Open"), (&cfg.lock_key(), "Lock")]);
    }
}

fn write(data: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(data.as_bytes())?;
    out.flush()
}
pub struct Ansi { linux: bool, previous: Vec<Row>, geometry: (usize, usize), asleep: bool }
impl Ansi {
    pub fn enter(linux: bool) -> io::Result<Self> {
        write(if linux { "\x1b[?25l" } else { "\x1b[?1049h\x1b[?25l" })?;
        Ok(Self { linux, previous: Vec::new(), geometry: (0, 0), asleep: false })
    }
    pub fn draw(&mut self, cfg: &Config, f: &Frame<'_>, size: (usize, usize)) -> io::Result<()> {
        if f.screen == Screen::Sleep {
            if !self.asleep { write("\x1b[0;30;40m\x1b[2J\x1b[H")?; }
            self.asleep = true;
            self.previous.clear();
            return Ok(());
        }
        self.asleep = false;
        let (cols, rows) = size;
        let (w, h) = (cols.min(64), rows.min(21));
        let mut c = Canvas { rows: vec![vec![(b' ', BASE); w]; h], w, h };
        if w < 40 || h < 14 {
            c.center(h / 2, "Need 40x14 terminal", BASE);
        } else {
            match f.screen {
                Screen::Home => c.home(cfg, f),
                Screen::Scope(i) => {
                    c.text(0, 0, &format!("> {}", cfg.labels[i]), BASE);
                    c.line(0, 1, w);
                    c.center(h / 2, "Outside the Home prototype", DIM);
                    c.footer(&[("Esc", "Back")]);
                }
                Screen::Lock(armed) => {
                    c.text(0, 0, "[ LOCKED ]", SELECTED);
                    c.center(h / 2 - 1, &f.clock, BASE);
                    c.center(h / 2 + 1, &f.date, DIM);
                    c.footer(if armed { &[("Enter", "Unlock")] } else { &[("Tab", "Then Enter")] });
                }
                Screen::Sleep => unreachable!(),
            }
        }
        let attrs = [
            format!("\x1b[0;{};{};{}m", 30 + cfg.fg, 40 + cfg.bg, if cfg.bright { 1 } else { 22 }),
            format!("\x1b[0;{};{}m", 30 + cfg.bg, 40 + cfg.fg + if cfg.bright && !self.linux { 60 } else { 0 }),
            format!("\x1b[0;{};{}m", 30 + cfg.fg, 40 + cfg.bg),
        ];
        let mut out = String::new();
        if size != self.geometry || self.previous.is_empty() {
            let _ = write!(out, "{}\x1b[2J", attrs[BASE]);
            self.previous.clear();
            self.geometry = size;
        }
        for (i, row) in c.rows.iter().enumerate() {
            if self.previous.get(i) == Some(row) { continue; }
            let _ = write!(out, "\x1b[{};{}H", (rows - h) / 2 + i + 1, (cols - w) / 2 + 1);
            let mut style = usize::MAX;
            for &(byte, next) in row {
                if next != style { out.push_str(&attrs[next]); style = next; }
                out.push(char::from(byte));
            }
        }
        self.previous = c.rows;
        if !out.is_empty() { write(&out)?; }
        Ok(())
    }
}
impl Drop for Ansi {
    fn drop(&mut self) {
        let _ = write(if self.linux { "\x1b[0m\x1b[2J\x1b[H\x1b[?25h" }
                      else { "\x1b[0m\x1b[?1049l\x1b[?25h" });
    }
}
