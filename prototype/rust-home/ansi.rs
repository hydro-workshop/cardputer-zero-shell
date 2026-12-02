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
    fn hold_popup(&mut self, kind: crate::gesture::Hold, remaining: u8) {
        let (width, height) = (25, 5);
        let (x, y) = ((self.w - width) / 2, (self.h - height) / 2);
        let border = format!("+{}+", "-".repeat(width - 2));
        for row in 0..height {
            if row == 0 || row + 1 == height {
                self.text(x, y + row, &border, DIM);
            } else {
                self.padded(x, y + row, width, "", BASE);
                self.text(x, y + row, "|", DIM);
                self.text(x + width - 1, y + row, "|", DIM);
            }
        }
        self.text(x + (width - kind.title().len()) / 2, y + 1, kind.title(), BASE);
        let fill = (19 * usize::from(remaining) / 100).max(1);
        self.text(x + 3, y + 3, &"#".repeat(fill), SELECTED);
        self.text(x + 3 + fill, y + 3, &"-".repeat(19 - fill), DIM);
    }
    fn home(&mut self, cfg: &Config, f: &Frame<'_>) {
        let split = if cfg.visible { self.w * 5 / 8 } else { self.w };
        let menu = split - usize::from(cfg.visible);
        let body = self.h;
        for (index, icon) in [
            ["+---+", "|| ||", "+---+"], ["+---+", "|>_ |", "+---+"],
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
            self.right(0, f.status.battery_percent(), BASE);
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
    }
    fn padded(&mut self, x: usize, y: usize, width: usize, text: &str, style: usize) {
        if let Some(row) = self.rows.get_mut(y) {
            for (i, cell) in row.iter_mut().skip(x).take(width).enumerate() {
                *cell = (*text.as_bytes().get(i).unwrap_or(&b' '), style);
            }
        }
    }
    fn right(&mut self, y: usize, text: &str, style: usize) {
        if text.len() <= self.w { self.text(self.w - text.len(), y, text, style); }
    }
    fn header(&mut self, title: &str, mode: &str) {
        self.text(0, 0, &format!("> {title}"), BASE);
        self.right(0, mode, SELECTED);
        self.line(0, 1, self.w);
    }
    fn apps(&mut self, cfg: &Config, f: &Frame<'_>) {
        self.header(&cfg.labels[0], if cfg.grid { "[GRID]" } else { "[LIST]" });
        let state = f.state;
        if state.apps.is_empty() {
            self.center(self.h / 2 - 2, if cfg.grid { "[ ] [ ] [ ]" } else { "[-]  ------" }, DIM);
            self.center(self.h / 2, "No apps installed", BASE);
        } else {
            use crate::state::{app_label, viewport_start, grid};
            let columns = if cfg.grid { grid(self.w) } else { 1 };
            let cell = (self.w - 3) / columns;
            let row_width = if cfg.grid { cell - 1 } else { self.w - 2 };
            let rows = (self.h - 4) / 2;
            let start = viewport_start(state.app, state.apps.len(), columns, rows);
            for (i, name) in state.apps.iter().skip(start).take(columns * rows).enumerate() {
                let selected = start + i == state.app;
                let x = 1 + cell * (i % columns);
                let y = 3 + (i / columns) * 2;
                let label = app_label(name, row_width - 4);
                self.padded(x, y, row_width, &format!(" {} {label}", if selected { ">" } else { " " }),
                    if selected { SELECTED } else { BASE });
            }
            if start > 0 { self.text(self.w - 1, 3, "^", DIM); }
            if start + columns * rows < state.apps.len() { self.text(self.w - 1, self.h - 3, "v", DIM); }
        }
        let key = cfg.key(6);
        let mut keys = vec![(&*key, "View"), ("Shift+R", "Running")];
        if self.w >= 46 { keys.push(("Esc", "Back")); }
        if state.installed { keys.insert(0, ("Enter", "Open")); }
        self.footer(&keys);
    }
    fn running(&mut self, cfg: &Config, f: &Frame<'_>) {
        self.header("Running apps", "");
        let apps = f.state.running_apps();
        let selected = f.state.current_running(&apps);
        if apps.is_empty() { self.center(self.h / 2, "No apps running", BASE); }
        for (i, &app) in apps.iter().enumerate() {
            let label = crate::State::running_label(app, cfg);
            self.padded(1, 3 + i * 2, self.w - 2, label, if selected == Some(app) { SELECTED } else { BASE });
        }
        if apps.is_empty() { self.footer(&[("Esc", "Back")]); }
        else { self.footer(&[("Enter", "Resume"), ("Esc", "Back")]); }
    }
    fn files(&mut self, cfg: &Config, f: &Frame<'_>) {
        use crate::files::Body;
        let files = f.files.as_ref().unwrap();
        let preview = files.body.preview();
        self.header(&cfg.files_label, if preview { "[READ]" } else { "" });
        self.text(0, 2, &files.location, DIM);
        match &files.body {
            Body::Directory { rows, .. } => {
                for (i, row) in rows.iter().enumerate() {
                    let label = format!("{}{}", row.kind.marker(), row.name);
                    self.padded(1, 4 + i, self.w - 2, &label, if row.selected { SELECTED } else { BASE });
                }
            }
            Body::Preview(lines) => {
                for (i, line) in lines.iter().enumerate() { self.text(0, i + 4, line, BASE); }
            }
        }
        self.text(0, self.h - 3, &files.status, DIM);
        let keys = crate::file_keys(cfg, preview, f.escape_hold);
        self.footer(&keys.iter().map(|(k, action)| (&**k, *action)).collect::<Vec<_>>());
    }
    fn store(&mut self, cfg: &Config, f: &Frame<'_>) {
        let view = &f.state.store.as_ref().unwrap().view;
        if let Some(detail) = &view.details {
            self.header("Store", "[Details]");
            self.text(1, 2, &detail.name, BASE);
            for (i, line) in detail.versions.iter().chain(&detail.description).enumerate() {
                self.text(1, 3 + i, line, DIM);
            }
            self.text(1, self.h - 4, &detail.notice, BASE);
            self.text(1, self.h - 3, &detail.command, BASE);
            let mut keys = vec![("R", "Refresh"), ("Esc", "Back")];
            if let Some(action) = detail.action { keys.insert(0, ("Enter", action)); }
            self.footer(&keys);
            return;
        }
        self.header("Store", "");
        self.text(1, 2, &view.heading, DIM);
        for (i, row) in view.rows.iter().take(self.h - 7).enumerate() {
            let width = self.w - 2;
            let text = if view.catalogue {
                format!(" {}", row.label)
            } else {
                let label = crate::state::app_label(&row.label, width.saturating_sub(row.status.len() + 3));
                format!(" {label:<n$}{}", row.status, n = width - row.status.len() - 2)
            };
            self.padded(1, 3 + i, width, &text, if row.selected { SELECTED } else { BASE });
        }
        if !view.catalogue {
            for (i, detail) in view.detail.iter().enumerate() { self.text(1, self.h - 4 + i, detail, DIM); }
        }
        let movement = cfg.movement();
        let enter = if view.catalogue {
            if self.w < 44 { "Info" } else { "Details" }
        } else { "Get" };
        let move_label = if view.catalogue && self.w == 40 { "Nav" } else { "Move" };
        let exit = crate::app_exit_keys(cfg, f.escape_hold);
        let mut keys = vec![(&*movement, move_label), ("Enter", enter)];
        if !f.escape_hold || self.w >= 48 { keys.push(("R", "Refresh")); }
        keys.push((&exit.0, exit.1));
        self.footer(&keys);
    }

    fn terminal(&mut self, f: &Frame<'_>) {
        let pane = &f.state.terminal.as_ref().unwrap().view;
        self.header(crate::TERM_LABEL, if pane.offset > 0 { "[HISTORY]" } else { "" });
        for (y, text) in pane.lines.iter().take(self.h - 4).enumerate() {
            self.text(0, y + 2, text, BASE);
        }
        if let Some((row, col)) = pane.cursor.filter(|&(row, col)| row < self.h - 4 && col < self.w) {
            self.rows[row + 2][col].1 = SELECTED;
        }
        self.text(0, self.h - 2, pane.message, DIM);
        self.footer(&[(if f.escape_hold { "Hold Esc" } else { "Ctrl-]" }, "Exit"), ("Ctrl-^", "Lock"), ("^Space", "Home")]);
    }
    fn system(&mut self, cfg: &Config, f: &Frame<'_>) {
        self.header(&cfg.labels[2], "");
        let body = self.h - 4;
        for (i, (label, value)) in [("Battery", &*f.status.battery), ("Wi-Fi", f.status.wifi),
                                     ("Uptime", &*f.status.uptime)].into_iter().enumerate() {
            let y = 2 + body * i / 3;
            self.text(0, y, label, DIM);
            self.right(y, value, BASE);
            if i == 0 && self.h >= 17 {
                if let Some(capacity) = value.split_once('%').and_then(|(n, _)| n.parse::<usize>().ok()) {
                    let (count, width) = if self.w - 2 >= 18 { (4, 3) } else { (3, 2) };
                    let filled = ((capacity * count + 50) / 100).max(usize::from(capacity > 0));
                    for row in [y + 1, y + 2] {
                        self.text(1, row, "[", DIM);
                        for cell in 0..count {
                            let active = cell < filled;
                            self.padded(2 + cell * (width + 1), row, width,
                                if active { "" } else { "..." }, if active { SELECTED } else { DIM });
                        }
                        self.text(1 + count * (width + 1), row, "]", DIM);
                    }
                } else { self.text(1, y + 1, "[ -- ]", DIM); }
            }
            if i < 2 { self.line(0, 1 + body * (i + 1) / 3, self.w); }
        }
        self.footer(&[("Esc", "Back")]);
    }
    fn settings(&mut self, cfg: &Config, f: &Frame<'_>) {
        self.header(&cfg.labels[3], "");
        let state = f.state;
        let values = state.values(cfg);
        let len = values.len();
        let body = self.h - 4 - usize::from(!state.notice.is_empty());
        let visible = len.min(body);
        let first = state.settings.saturating_sub(visible / 2).min(len - visible);
        for (slot, (name, value)) in values.into_iter().skip(first).take(visible).enumerate() {
            let i = first + slot;
            let top = 2 + body * slot / visible;
            let bottom = 2 + body * (slot + 1) / visible;
            let y = (top + bottom - 1) / 2;
            let selected = i == state.settings;
            let style = if selected { SELECTED } else { BASE };
            if selected {
                self.padded(1, y, self.w - 2, "", style);
                self.text(2, y, ">", style);
            }
            self.text(4, y, name, style);
            if !value.is_empty() {
                let value = if 4 + name.len() + 2 + value.len() + 4 <= self.w - 2 {
                    format!("[ {value} ]")
                } else { value };
                self.text(self.w - 2 - value.len(), y, &value, style);
            }
        }
        if !state.notice.is_empty() { self.text(2, self.h - 3, &state.notice, BASE); }
        let action = state.settings_action();
        self.footer(&[(&cfg.movement(), "Move"), ("Enter", action), ("Esc", "Back")]);
    }
    fn timezone(&mut self, f: &Frame<'_>) {
        let Some(view) = &f.timezone else { return; };
        self.header("Timezone", "");
        self.text(2, 2, &view.current, BASE);
        if let Some(zone) = &view.confirm {
            self.text(2, 4, "Set system timezone to", DIM);
            self.text(2, 6, zone, SELECTED);
            self.text(2, 8, "System authorization may be required", DIM);
        } else {
            self.text(2, 3, &view.heading, DIM);
            if view.rows.is_empty() {
                self.text(2, 5, view.message, BASE);
            }
            for (slot, (name, selected, current)) in view.rows.iter().enumerate() {
                let y = 4 + slot;
                let style = if *selected { SELECTED } else { BASE };
                if *selected {
                    self.padded(1, y, self.w - 2, "", style);
                    self.text(1, y, ">", style);
                }
                self.text(3, y, name, style);
                if *current { self.text(self.w - 9, y, "Current", style); }
            }
            self.text(2, self.h - 3, view.notice, BASE);
        }
        self.footer(&view.actions);
    }
    fn updates(&mut self, f: &Frame<'_>) {
        self.header("Updates", "");
        for (i, line) in f.state.updates.rows().iter().enumerate() {
            self.text(1, 2 + i * 2, line, if i == 0 { DIM } else { BASE });
        }
        let mut keys = Vec::new();
        if let Some(action) = f.state.updates.action() { keys.push(("Enter", action)); }
        keys.push(("Esc", "Back"));
        self.footer(&keys);
    }
    fn wifi(&mut self, cfg: &Config, f: &Frame<'_>) {
        let Some(view) = &f.wifi else { return; };
        self.header(view.title, "");
        for (i, (label, selected)) in view.rows.iter().enumerate() {
            let row = format!("{}{label}", if *selected { "> " } else { "  " });
            self.padded(0, i + 2, self.w, &row, if *selected { SELECTED } else { BASE });
        }
        self.text(0, self.h - 3, view.notice, BASE);
        let movement = cfg.movement();
        let mut keys: Vec<(&str, &str)> = view.actions.iter().copied().collect();
        if view.movement { keys.insert(0, (&movement, "Move")); }
        self.footer(&keys);
    }
    fn lock(&mut self, cfg: &Config, f: &Frame<'_>, armed: bool) {
        self.text(0, 0, "[ LOCKED ]", SELECTED);
        if cfg.visible {
            self.right(0, &format!("BAT {}  WI-FI {}", f.status.battery, f.status.wifi), DIM);
        }
        let glyph_width = if self.w >= 54 { 3 } else { 2 };
        let start = if self.h >= 17 { 3 } else { 2 };
        let rows: &[usize] = if self.h >= 17 { &[0, 1, 1, 2, 3, 3, 4] } else { &[0, 1, 2, 3, 4] };
        let glyphs: Vec<_> = f.lock_clock.bytes().map(|ch| {
            crate::pixel::DIGITS[if ch == b':' { 10 } else { usize::from(ch - b'0') }]
        }).collect();
        let width = glyphs.iter().map(|g| g[0].len() * glyph_width).sum::<usize>() + 2 * glyphs.len().saturating_sub(1);
        for (line, &row) in rows.iter().enumerate() {
            let mut x = self.w.saturating_sub(width) / 2;
            for glyph in &glyphs {
                for dot in glyph[row].bytes() {
                    if dot == b'1' { self.padded(x, start + line, glyph_width, "", SELECTED); }
                    x += glyph_width;
                }
                x += 2;
            }
        }
        self.center(start + rows.len() + 1, &f.lock_date, BASE);
        self.center(self.h - 4, f.state.caption(), DIM);
        self.line(0, self.h - 2, self.w);
        let prompt = f.state.prompt();
        let x = self.w.saturating_sub(prompt.len()) / 2;
        self.text(x, self.h - 1, prompt, BASE);
        if armed || f.state.confirm { self.text(x, self.h - 1, "Enter", SELECTED); }
        else {
            self.text(x, self.h - 1, "Tab", SELECTED);
            self.text(x + 9, self.h - 1, "Enter", SELECTED);
        }
    }

}

fn write(data: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(data.as_bytes())?;
    out.flush()
}
pub fn authentication_prompt() -> io::Result<()> {
    write("\x1b[0m\x1b[2J\x1b[H\x1b[?25hTimezone authorization\r\nCtrl+C cancels\r\n\r\n")
}

pub struct Ansi { linux: bool, previous: Vec<Row>, geometry: (usize, usize), asleep: bool, palette: Option<(usize, usize, bool)> }
impl Ansi {
    pub fn enter(linux: bool) -> io::Result<Self> {
        write(if linux { "\x1b[?25l" } else { "\x1b[?1049h\x1b[?25l" })?;
        Ok(Self { linux, previous: Vec::new(), geometry: (0, 0), asleep: false, palette: None })
    }
    pub fn resume(&mut self) -> io::Result<()> {
        self.previous.clear();
        write("\x1b[?25l")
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
            c.text(0, 0, if matches!(f.screen, Screen::Lock(_)) { f.state.prompt() } else { "Need 40x14" }, BASE);
        } else {
            match f.screen {
                Screen::Home => c.home(cfg, f),
                Screen::Apps => c.apps(cfg, f),
                Screen::Running => c.running(cfg, f),
                Screen::Files => c.files(cfg, f),
                Screen::Terminal => c.terminal(f),
                Screen::Store => c.store(cfg, f),
                Screen::System => c.system(cfg, f),
                Screen::Settings => c.settings(cfg, f),
                Screen::Wifi => c.wifi(cfg, f),
                Screen::Updates => c.updates(f),
                Screen::Timezone => c.timezone(f),
                Screen::Lock(armed) => c.lock(cfg, f, armed),
                Screen::Sleep => unreachable!(),
            }
            if let Some((kind, remaining)) = f.hold_popup { c.hold_popup(kind, remaining); }
        }
        let attrs = [
            format!("\x1b[0;{};{};{}m", 30 + cfg.fg, 40 + cfg.bg, if cfg.bright { 1 } else { 22 }),
            format!("\x1b[0;{};{}m", 30 + cfg.bg, 40 + cfg.fg + if cfg.bright && !self.linux { 60 } else { 0 }),
            format!("\x1b[0;{};{}m", 30 + cfg.fg, 40 + cfg.bg),
        ];
        let mut out = String::new();
        let palette = Some((cfg.fg, cfg.bg, cfg.bright));
        if size != self.geometry || self.previous.is_empty() || palette != self.palette {
            self.palette = palette;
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
