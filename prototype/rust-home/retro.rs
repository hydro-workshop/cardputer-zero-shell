//! Monochrome pixel layouts. State, input and app panes are shared with Collage.
use super::*;
use crate::state::{app_label, PIXEL_APP_COLUMNS};

const LIST_TOP: u16 = 22;
const LIST_ROW: u16 = 30;
const SETTINGS_ROW: u16 = 24;
const SETTINGS_VISIBLE: usize = 5;
const LIST_LABEL_X: u16 = 20;
const LIST_VALUE_RIGHT: u16 = 306;
const STORE_NAME_WIDTH: u16 = 320 - 2 * LIST_LABEL_X;
const STORE_TOP: u16 = 32;
const STORE_ROW: u16 = 25;
const MENU_ROW: u16 = 25;

fn content_row(y: u16, height: u16) -> Rect {
    [CONTENT_MARGIN, y, W as u16 - CONTENT_MARGIN, height]
}

pub(super) fn store_travel(value: &str) -> u16 {
    (value.chars().count() as u16 * 12).saturating_sub(2 + STORE_NAME_WIDTH)
}

impl Pixel {
    pub(super) fn draw_retro(&mut self, cfg: &Config, frame: &Frame<'_>) {
        match frame.screen {
            Screen::Home => self.retro_home(cfg, frame),
            Screen::Apps => self.apps(cfg, frame),
            Screen::Files => self.files(cfg, frame),
            Screen::Terminal => self.terminal(frame),
            Screen::Store => self.store(cfg, frame),
            Screen::System => self.system(cfg, frame),
            Screen::Settings => self.settings(cfg, frame),
            Screen::Wifi => self.wifi(cfg, frame),
            Screen::Updates => self.updates(frame),
            Screen::Timezone => self.timezone(frame),
            Screen::Lock(armed) => self.lock(cfg, frame, armed),
            Screen::Sleep => {}
        }
    }
    fn footer(&mut self, keys: &[(&str, &str)], notice: &str) {
        self.zone(41, [2, 152, 316, 16], &format!("{keys:?}\n{notice}"), |p| {
            p.rect(2, 152, 316, 1, p.quiet);
            if !notice.is_empty() { p.text(3, 158, notice, p.ink, 1); return; }
            let mut x = 3;
            for &(key, action) in keys {
                let width = Self::width(key, 1) + 4;
                if x + width + 4 + Self::width(action, 1) > CONTENT_RIGHT { break; }
                p.rect(x, 156, width, 11, p.accent);
                p.text(x + 2, 158, key, p.bg, 1);
                p.text(x + width + 4, 158, action, p.ink, 1);
                x += width + Self::width(action, 1) + 13;
            }
        });
    }
    fn right(&mut self, edge: u16, y: u16, text: &str, color: u16, scale: u16) {
        self.text(edge.saturating_sub(Self::width(text, scale)), y, text, color, scale);
    }
    fn header(&mut self, title: &str, mode: &str) {
        self.zone(40, content_row(2, 19), &format!("{title}\n{mode}"), |p| {
            let room = if mode.is_empty() { 310 } else { 299_u16.saturating_sub(Self::width(mode, 1)) };
            let (title, scale) = Self::fit(title, room);
            p.text(3, 3 + if scale == 1 { 4 } else { 0 }, &title, p.ink, scale);
            if !mode.is_empty() {
                let width = Self::width(mode, 1) + 8;
                p.rect(CONTENT_RIGHT - width, 4, width, 12, p.accent);
                p.right(314, 6, mode, p.bg, 1);
            }
            p.rect(2, 20, 316, 1, p.quiet);
        });
    }
    fn menu_row(&mut self, slot: usize, bounds: Rect, selected: bool, content: &str,
                rail: Option<ScrollRail>, paint: impl FnOnce(&mut Self, u16)) {
        self.zone(slot, bounds, &format!("{selected}\n{content}\n{rail:?}"), |p| {
            let [x, y, width, height] = bounds;
            let color = p.selection([x, y + 1, width, height - 2], selected);
            paint(p, color);
            // Repaint the overlapping rail whenever this row is redrawn.
            if let Some(rail) = rail { p.paint_scroll_rail(rail); }
        });
    }
    fn list_row(&mut self, slot: usize, y: u16, height: u16, (label, value): (&str, &str),
                selected: bool, rail: Option<ScrollRail>) {
        self.menu_row(slot, content_row(y, height), selected, &format!("{label}\n{value}"), rail, |p, color| {
            let room = LIST_VALUE_RIGHT - LIST_LABEL_X;
            let (label, value) = (Self::ascii(label), Self::ascii(value));
            let value_scale = if Self::width(&label, 2) + 12 + Self::width(&value, 2) <= room { 2 } else { 1 };
            let (label, label_scale) = Self::fit(&label, room.saturating_sub(
                if value.is_empty() { 0 } else { Self::width(&value, value_scale).min(room / 2) + 12 }));
            let value = app_label(&value, usize::from(room.saturating_sub(Self::width(&label, label_scale) + 12) / (6 * value_scale)));
            let text_y = |scale| y + (height - 7 * scale) / 2;
            p.text(LIST_LABEL_X, text_y(label_scale), &label, color, label_scale);
            p.right(LIST_VALUE_RIGHT, text_y(value_scale), &value, color, value_scale);
        });
    }
    fn ascii(value: &str) -> std::borrow::Cow<'_, str> {
        app_label(value, usize::MAX)
    }
    fn fit(value: &str, room: u16) -> (std::borrow::Cow<'_, str>, u16) {
        let label = app_label(value, usize::from((room + 1) / 6));
        let scale = if Self::width(&label, 2) <= room { 2 } else { 1 };
        (label, scale)
    }
    fn paint_scroll_rail(&mut self, rail: ScrollRail) {
        self.rect(316, rail.top, 4, rail.height, self.selection_tint());
        self.rect(316, rail.thumb_top, 4, rail.thumb_height, self.accent);
    }
    fn apps(&mut self, cfg: &Config, f: &Frame<'_>) {
        use crate::state::viewport_start;
        self.header(&cfg.labels[0], if cfg.grid { "grid" } else { "list" });
        let state = f.state;
        if state.apps.is_empty() {
            self.zone(0, [2, 24, 316, 123], "empty", |p| {
                p.spans(149, 62, TERMINAL_ICON, 2, p.quiet);
                p.center(91, "No apps installed", p.ink, 1);
            });
        } else {
            let (columns, rows) = if cfg.grid { (PIXEL_APP_COLUMNS, 2) } else { (1, LIST_VISIBLE) };
            let first = viewport_start(state.app, state.apps.len(), columns, rows);
            if cfg.grid {
                const GRID_TOP: u16 = 26;
                const CELL_W: u16 = 62;
                const CELL_H: u16 = 59;
                const TILE_W: u16 = CELL_W - 5;
                for slot in 0..columns * rows {
                    let x = 5 + (slot % columns) as u16 * CELL_W;
                    let y = GRID_TOP + (slot / columns) as u16 * CELL_H;
                    let name = state.apps.get(first + slot);
                    let selected = first + slot == state.app;
                    self.zone(slot, [x, y, TILE_W, CELL_H], &format!("{selected}\n{}", name.map_or("", String::as_str)), |p| {
                        let Some(name) = name else { return; };
                        if selected {
                            p.rect(x, y + 1, TILE_W, CELL_H - 3, p.selection_tint());
                            p.rect(x + 3, y + 4, 3, CELL_H - 8, p.accent);
                        }
                        let color = if selected { p.accent } else { p.ink };
                        let icon = match name.as_str() {
                            "Files" => ICONS[1],
                            "Store" => ICONS[0],
                            _ => TERMINAL_ICON,
                        };
                        p.spans(x + (TILE_W - 22) / 2, y + 9, icon, 2, color);
                        let room = TILE_W - 9;
                        let label = app_label(name, usize::from((room + 1) / 6));
                        let scale = if Self::width(&label, 2) <= room { 2 } else { 1 };
                        p.text(x + (TILE_W - Self::width(&label, scale)) / 2,
                            y + 34 + 7 * (2 - scale) / 2, &label, color, scale);
                    });
                }
                let height = CELL_H * rows as u16;
                let count = state.apps.len().div_ceil(columns);
                self.zone(20, [316, GRID_TOP, 4, height], &format!("{}/{count}", first / columns), |p| {
                    if let Some(rail) = ScrollRail::new(GRID_TOP, height, first / columns, count, rows) {
                        p.paint_scroll_rail(rail);
                    }
                });
            } else {
                let rail = ScrollRail::new(LIST_TOP, LIST_ROW * rows as u16, first, state.apps.len(), rows);
                for slot in 0..rows {
                    let name = state.apps.get(first + slot).map_or("", String::as_str);
                    let label = app_label(name, usize::from((LIST_VALUE_RIGHT - LIST_LABEL_X + 1) / 6));
                    self.list_row(slot, LIST_TOP + slot as u16 * LIST_ROW, LIST_ROW, (&label, ""),
                                  first + slot == state.app, rail);
                }
            }
        }
        let key = cfg.key(6);
        let mut move_keys = cfg.movement();
        if cfg.grid { move_keys.push_str(&format!(" {}/{}", cfg.key(2), cfg.key(3))); }
        let mut keys = vec![(&*move_keys, "Move"), (&*key, "View"), ("Alt+Tab", "Switch")];
        if state.installed { keys.insert(1, ("Enter", "Open")); }
        self.footer(&keys, "");
    }
    fn store_name(&mut self, y: u16, name: &str, offset: u16, color: u16) {
        let clip = self.clip;
        self.clip = [LIST_LABEL_X, y, STORE_NAME_WIDTH, 14];
        let name = Self::ascii(name);
        let skipped = usize::from(offset / 12).min(name.len());
        self.text(LIST_LABEL_X - offset % 12, y, &name[skipped..], color, 2);
        self.clip = clip;
    }

    fn store_details(&mut self, detail: &crate::store::Details, offset: u16) {
        self.header("Store", "Details");
        self.zone(0, [2, 27, 316, 20], &format!("{offset}\n{}", detail.name), |p| {
            p.store_name(30, &detail.name, offset, p.ink);
        });
        for (i, version) in detail.versions.iter().enumerate() {
            let y = 52 + i as u16 * 10;
            self.zone(1 + i, [2, y, 316, 9], version, |p| p.text(LIST_LABEL_X, y, version, p.ink, 1));
        }
        for (i, line) in detail.description.iter().enumerate() {
            let y = 79 + i as u16 * 9;
            self.zone(3 + i, [2, y, 316, 9], line, |p| p.text(LIST_LABEL_X, y, line, p.quiet, 1));
        }
        for (i, line) in [&detail.notice, &detail.command].into_iter().enumerate() {
            let y = 131 + i as u16 * 10;
            self.zone(8 + i, [2, y, 316, 9], line, |p| p.text(LIST_LABEL_X, y, line, p.ink, 1));
        }
        let mut keys = vec![("R", "Refresh"), ("Esc", "Back")];
        if let Some(action) = detail.action { keys.insert(0, ("Enter", action)); }
        self.footer(&keys, "");
    }

    fn store(&mut self, cfg: &Config, f: &Frame<'_>) {
        let view = &f.state.store.as_ref().unwrap().view;
        if let Some(detail) = &view.details {
            self.store_details(detail, f.store_offset);
            return;
        }
        self.header("Store", "");
        self.zone(11, [2, 22, 316, 10], &view.heading, |p| p.text(LIST_LABEL_X, 23, &view.heading, p.quiet, 1));
        let rail = ScrollRail::new(STORE_TOP, STORE_ROW * LIST_VISIBLE as u16, view.first, view.count, LIST_VISIBLE);
        for slot in 0..LIST_VISIBLE {
            let (label, status, selected) = view.rows.get(slot)
                .map_or(("", "", false), |row| (row.label.as_str(), row.status.as_str(), row.selected));
            let y = STORE_TOP + slot as u16 * STORE_ROW;
            if view.catalogue {
                let offset = if selected { f.store_offset } else { 0 };
                self.menu_row(slot, content_row(y, STORE_ROW), selected, &format!("{offset}\n{label}"),
                              rail, |p, color| p.store_name(y + (STORE_ROW - 14) / 2, label, offset, color));
            } else {
                self.list_row(slot, y, STORE_ROW, (label, status), selected, rail);
            }
        }
        if !view.catalogue {
            for (i, detail) in view.detail.iter().enumerate() {
                let y = 133 + i as u16 * 9;
                self.zone(12 + i, [2, y, 316, 9], detail, |p| p.text(3, y, detail, p.quiet, 1));
            }
        }
        let enter = if view.catalogue { "Details" } else { "Get" };
        let exit = crate::app_exit_keys(cfg, f.escape_hold);
        self.footer(&[(&cfg.movement(), "Move"), ("Enter", enter), ("R", "Refresh"), (&exit.0, exit.1)], "");
    }

    fn retro_mono(&mut self, x: u16, y: u16, text: &str, columns: usize) {
        for (column, ch) in text.chars().take(columns).enumerate() {
            let glyph = match ch {
                'a'..='z' => TERMINAL_LOWERCASE[ch as usize - 'a' as usize],
                ' '..='~' => GLYPHS[ch as usize - ' ' as usize],
                _ => GLYPHS[b'?' as usize - b' ' as usize],
            };
            self.spans(x + column as u16 * 6, y, glyph, 1, self.ink);
        }
    }
    fn terminal(&mut self, f: &Frame<'_>) {
        let pane = &f.state.terminal.as_ref().unwrap().view;
        self.header(crate::TERM_LABEL, if pane.offset > 0 { "History" } else { "" });
        for row in 0..15 {
            let y = 25 + row as u16 * 8;
            let empty = if row == 0 { pane.message } else { "" };
            let text = pane.lines.get(row).map_or(empty, String::as_str);
            let cursor = pane.cursor.filter(|&(at, col)| at == row && col < 52).map(|(_, col)| col);
            self.zone(row, [3, y, 313, 8], &format!("{cursor:?}:{text}"), |p| {
                p.retro_mono(3, y, text, 52);
                if let Some(col) = cursor { p.rect(3 + 6 * col as u16, y + 7, 5, 1, p.accent); }
            });
        }
        self.footer(&[(if f.escape_hold { "Hold Esc" } else { "Ctrl-]" }, "Exit"), ("Ctrl-^", "Lock"), ("Alt+Tab", "Switch")], "");
    }
    fn files(&mut self, cfg: &Config, f: &Frame<'_>) {
        use crate::files::{Body, Kind};
        let files = f.files.as_ref().unwrap();
        let preview = files.body.preview();
        self.header(&cfg.files_label, if preview { "Read" } else { "" });
        self.zone(11, [2, 22, 316, 10], &files.location, |p| p.text(5, 23, &app_label(&files.location, 51), p.quiet, 1));
        match &files.body {
            Body::Directory { rows, first, count } => {
                const TOP: u16 = 32;
                const ROW: u16 = 28;
                let rail = ScrollRail::new(TOP, ROW * LIST_VISIBLE as u16, *first, *count, LIST_VISIBLE);
                for slot in 0..LIST_VISIBLE {
                    let (name, kind, selected) = rows.get(slot)
                        .map_or(("", "", false), |row| (row.name.as_str(), match row.kind { Kind::Directory => "Dir", Kind::File => "File", Kind::Other => "Other" }, row.selected));
                    self.list_row(slot, TOP + slot as u16 * ROW, ROW, (name, kind), selected, rail);
                }
            }
            Body::Preview(lines) => {
                for i in 0..11 {
                    let line = lines.get(i).map_or("", String::as_str);
                    let y = 35 + i as u16 * 10;
                    self.zone(i, [2, y, 316, 10], line, |p| p.retro_mono(3, y + 1, line, 47));
                }
            }
        }
        self.zone(12, [2, 145, 316, 7], &files.status, |p| p.text(3, 145, &files.status, p.quiet, 1));
        let keys = crate::file_keys(cfg, preview, f.escape_hold);
        self.footer(&keys.iter().map(|(k, action)| (&**k, *action)).collect::<Vec<_>>(), "");
    }
    fn system(&mut self, cfg: &Config, f: &Frame<'_>) {
        self.header(&cfg.labels[2], "");
        let status = f.status;
        let network = app_label(status.home_network(), 23);
        let strength = status.home_bars();
        for (id, y, label, value) in [
            (0, 31, "Battery", status.battery_percent()),
            (1, 69, "Wi-Fi", &network),
            (2, 107, "Uptime", &status.uptime),
        ] {
            let extra = match id {
                0 if status.battery.ends_with(" +") => "Charging",
                1 => status.signal.as_str(),
                _ => "",
            };
            self.zone(id, content_row(y, 36), &format!("{value}:{extra}:{strength}"), |p| {
                p.text(9, y + 2, label, p.quiet, 1);
                let (value, scale) = Self::fit(value, if id == 1 { 235 } else { 270 });
                p.right(308, y + 1, &value, p.ink, scale);
                if id == 1 { p.retro_bars(10, y + 24, strength); }
                p.right(308, y + 20, extra, p.quiet, 1);
                p.rect(2, y + 34, CONTENT_WIDTH, 1, p.quiet);
            });
        }
        self.footer(&[("Esc", "Back")], "");
    }
    fn retro_bars(&mut self, x: u16, bottom: u16, strength: u8) {
        for n in 0..4 {
            let h = 3 + n as u16 * 2;
            self.rect(x + n as u16 * 6, bottom - h, 4, h,
                if n < strength { self.accent } else { self.selection_tint() });
        }
    }
    fn settings(&mut self, cfg: &Config, f: &Frame<'_>) {
        self.header(f.state.settings_title(cfg), "");
        let values = f.state.values(cfg);
        let focus = f.state.settings;
        let first = (focus + 1).saturating_sub(SETTINGS_VISIBLE);
        let rail = ScrollRail::new(LIST_TOP, SETTINGS_ROW * SETTINGS_VISIBLE as u16, first, values.len(), SETTINGS_VISIBLE);
        for (slot, row) in values.iter().skip(first).take(SETTINGS_VISIBLE).enumerate() {
            let y = LIST_TOP + slot as u16 * SETTINGS_ROW;
            let value = if row.opens {
                if row.value.is_empty() { ">".to_owned() } else { format!("{} >", row.value) }
            } else { row.value.clone() };
            self.list_row(slot, y, SETTINGS_ROW, (row.label, &value), first + slot == focus, rail);
        }
        let movement = cfg.movement();
        let mut keys = vec![(movement.as_str(), "Move")];
        if let Some(action) = f.state.settings_action(cfg) { keys.push(("Enter", action)); }
        keys.push(("Esc", "Back"));
        self.footer(&keys, &f.state.notice);
    }
    fn timezone(&mut self, f: &Frame<'_>) {
        let Some(view) = &f.timezone else { return; };
        self.header("Timezone", "");
        self.zone(11, content_row(22, 12), &view.current, |p| p.text(5, 25, &view.current, p.ink, 1));
        let heading = if view.confirm.is_some() { "Set system timezone to" } else { &view.heading };
        self.zone(12, content_row(34, 12), heading, |p| p.text(5, 36, heading, p.quiet, 1));
        if let Some(zone) = &view.confirm {
            self.zone(0, content_row(46, 55), zone, |p| {
                let scale = if Self::width(zone, 2) <= 300 { 2 } else { 1 };
                p.text(5, 54, zone, p.ink, scale);
                p.text(5, 82, "System authorization may be required", p.quiet, 1);
            });
        } else {
            const TOP: u16 = 46;
            const ROW: u16 = 23;
            let rail = ScrollRail::new(TOP, ROW * LIST_VISIBLE as u16, view.first, view.count, LIST_VISIBLE);
            for slot in 0..LIST_VISIBLE {
                if let Some((label, selected, current)) = view.rows.get(slot) {
                    let badge = if *current { "Current" } else { "" };
                    self.list_row(slot, TOP + slot as u16 * ROW, ROW, (label, badge), *selected, rail);
                } else {
                    let label = if slot == 0 { view.message } else { "" };
                    self.list_row(slot, TOP + slot as u16 * ROW, ROW, (label, ""), false, rail);
                }
            }
            self.zone(10, content_row(140, 11), view.notice, |p| p.text(5, 143, view.notice, p.ink, 1));
        }
        self.footer(&view.actions, "");
    }
    fn updates(&mut self, f: &Frame<'_>) {
        self.header("Updates", "");
        let rows = f.state.updates.rows();
        for (slot, y) in [27, 49, 72, 93, 115].into_iter().enumerate() {
            let line = rows.get(slot).map_or("", String::as_str);
            self.zone(slot, [2, y, 316, 16], line, |p| {
                p.text(8, y, line, if slot == 0 { p.quiet } else { p.ink }, 1);
            });
        }
        let mut keys = Vec::new();
        if let Some(action) = f.state.updates.action() { keys.push(("Enter", action)); }
        keys.push(("Esc", "Back"));
        self.footer(&keys, "");
    }
    fn wifi(&mut self, cfg: &Config, f: &Frame<'_>) {
        let Some(view) = &f.wifi else { return; };
        self.header(view.title, "");
        use crate::wifi::Layout;
        match view.layout {
            Layout::List { first, count, pinned, label_columns } => {
                let scroll_rows = LIST_VISIBLE - pinned;
                let rail = ScrollRail::new(LIST_TOP + pinned as u16 * LIST_ROW, LIST_ROW * scroll_rows as u16,
                                           first, count, scroll_rows);
                for slot in 0..LIST_VISIBLE {
                    let (row, selected) = view.rows.get(slot).map_or(("", false), |(label, selected)| (label.as_str(), *selected));
                    let (label, detail) = if count != 0 && slot >= pinned && row.len() > label_columns {
                        let (name, value) = row.split_at(label_columns);
                        (name.trim_end(), value.trim_start())
                    } else { (row, "") };
                    self.list_row(slot, LIST_TOP + slot as u16 * LIST_ROW, LIST_ROW, (label, detail), selected,
                                  rail.filter(|_| slot >= pinned));
                }
            }
            Layout::Menu { lead } => {
                for slot in 0..4 {
                    let name = view.rows[..lead].get(slot).map_or("", |(label, _)| label.as_str());
                    let y = 23 + slot as u16 * 8;
                    self.zone(slot + 11, [2, y, 316, 8], name, |p| p.text(LIST_LABEL_X, y, name, p.ink, 1));
                }
                for (slot, (label, selected)) in view.rows[lead..].iter().enumerate() {
                    self.list_row(slot, (25 + lead as u16 * 8).max(42) + slot as u16 * MENU_ROW, MENU_ROW, (label, ""), *selected, None);
                }
            }
            Layout::Compact => {
                for i in 0..8 {
                    let (label, selected) = view.rows.get(i).map_or(("", false), |(label, selected)| (label.as_str(), *selected));
                    let y = 24 + i as u16 * 14;
                    self.zone(i, content_row(y, 14), &format!("{selected}\n{label}"), |p| {
                        let color = p.selection(content_row(y, 12), selected);
                        p.text(5, y + 3, label, color, 1);
                    });
                }
            }
        }
        self.zone(10, [2, 143, 316, 8], view.notice, |p| p.text(3, 144, view.notice, p.ink, 1));
        let movement = cfg.movement();
        let mut keys: Vec<(&str, &str)> = view.actions.iter().copied().collect();
        if view.movement { keys.insert(0, (&movement, "Move")); }
        self.footer(&keys, "");
    }
    fn lock(&mut self, cfg: &Config, f: &Frame<'_>, armed: bool) {
        self.zone(40, content_row(2, 19), "Locked", |p| {
            p.text(3, 3, "Locked", p.ink, 2);
            p.rect(2, 20, 316, 1, p.quiet);
        });
        if cfg.visible {
            let network = app_label(f.status.home_network(), 23);
            let battery = f.status.battery_percent();
            let bars = f.status.home_bars();
            self.zone(0, [98, 3, 220, 15], &format!("{battery}:{network}:{bars}"), |p| {
                let value = format!("{network}  {battery}");
                p.right(313, 7, &value, p.quiet, 1);
                p.retro_bars(285 - Self::width(&value, 1), 15, bars);
            });
        }
        self.zone(1, [2, 37, 316, 60], &f.lock_clock, |p| p.center(39, &f.lock_clock, p.accent, 8));
        self.zone(2, [2, 106, 316, 17], &f.lock_date, |p| p.center(106, &f.lock_date, p.ink, 1));
        let caption = f.state.caption();
        self.zone(3, [2, 132, 316, 12], caption, |p| p.center(132, caption, p.quiet, 1));
        let keys: &[(&str, &str)] = if f.state.confirm { &[("Enter", "Sign out"), ("Esc", "Cancel")] }
            else if armed { &[("Enter", "Resume")] } else { &[("Tab", "then Enter")] };
        self.footer(keys, "");
    }
}
