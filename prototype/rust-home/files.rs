use crate::{Key, linux::{self, O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK, O_PATH}};
use std::{ffi::{CString, OsStr, OsString}, fs::{self, File, OpenOptions},
          io::{self, Read}, os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::OpenOptionsExt}},
          path::{Path, PathBuf}};

const LIMIT: usize = 16 * 1024;
#[derive(Clone, Copy, PartialEq, Eq)]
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

struct Entry { name: OsString, kind: Kind, order: String }

pub fn ascii(value: &str) -> String {
    value.chars().map(|c| if (' '..='~').contains(&c) { c } else { '?' }).collect()
}
fn clip(value: String, width: usize) -> String {
    if value.len() <= width { return value; }
    let tail = (width - 3) / 2;
    format!("{}...{}", &value[..width - 3 - tail], &value[value.len() - tail..])
}

pub struct Files {
    dir: Option<File>,
    path: PathBuf,
    entries: Vec<Entry>,
    index: usize,
    line: usize,
    preview: Option<(OsString, Vec<String>)>,
    wrapped: Vec<String>,
    width: usize,
    message: &'static str,
    directory_message: &'static str,
}

impl Files {
    pub fn open() -> Self {
        let path = crate::home_dir();
        let mut state = Self { path, dir: None, entries: Vec::new(), index: 0, line: 0,
            preview: None, wrapped: Vec::new(), width: 0, message: "", directory_message: "" };
        match OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(&state.path) {
            Ok(dir) => state.scan(dir, None),
            Err(_) => state.message = "Cannot read home directory",
        }
        state
    }

    fn scan(&mut self, dir: File, selected: Option<OsString>) {
        let result = (|| -> io::Result<_> {
            let descriptor = fd_path(&dir);
            let path = fs::read_link(&descriptor)?;
            let mut entries = Vec::new();
            let mut message = "";
            for item in fs::read_dir(descriptor)? {
                if entries.len() == 512 {
                    message = "Showing first 512 entries";
                    break;
                }
                let item = item?;
                let kind = match item.file_type() {
                    Ok(t) if t.is_dir() => Kind::Directory,
                    Ok(t) if t.is_file() => Kind::File,
                    _ => Kind::Other,
                };
                let name = item.file_name();
                let order = casefold(&display(&name));
                entries.push(Entry { name, kind, order });
            }
            entries.sort_unstable_by(|a, b| (a.kind != Kind::Directory, &a.order, &a.name)
                                     .cmp(&(b.kind != Kind::Directory, &b.order, &b.name)));
            Ok((path, entries, message))
        })();
        let Ok((path, entries, message)) = result else {
            self.message = "Cannot read directory";
            return;
        };
        self.index = selected.and_then(|name| entries.iter().position(|entry| entry.name == name)).unwrap_or(0);
        self.path = path;
        self.dir = Some(dir);
        self.entries = entries;
        self.message = message;
        self.directory_message = message;
    }

    fn directory(&mut self, name: &OsStr) {
        let Some(dir) = &self.dir else { return; };
        match open_at(dir, name, O_DIRECTORY | O_NOFOLLOW) {
            Ok(fd) => {
                let old = if name == ".." { self.path.file_name().map(OsStr::to_owned) } else { None };
                self.scan(fd, old);
            }
            Err(_) => self.message = "Cannot read directory",
        }
    }

    fn read(&mut self, name: OsString, kind: Kind) {
        self.preview = Some((name.clone(), Vec::new()));
        self.line = 0;
        self.width = 0;
        self.wrapped.clear();
        self.message = "Unsupported file type";
        if kind != Kind::File { return; }
        let result = (|| -> io::Result<Option<Vec<u8>>> {
            let Some(dir) = &self.dir else { return Ok(None); };
            // Pin the inode first. Opening its procfd is permitted only after checking its type.
            let pinned = open_at(dir, &name, O_PATH | O_NOFOLLOW)?;
            if !pinned.metadata()?.is_file() { return Ok(None); }
            let mut bytes = Vec::new();
            OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(fd_path(&pinned))?
                .take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        })();
        let bytes = match result {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return,
            Err(_) => { self.message = "Cannot read file"; return; }
        };
        if bytes.contains(&0) { return; }
        let partial = bytes.len() > LIMIT;
        let bytes = &bytes[..bytes.len().min(LIMIT)];
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) if partial && error.error_len().is_none() => {
                std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap()
            }
            Err(_) => return,
        };
        if text.is_empty() {
            self.message = "Empty file";
            return;
        }
        let lines = text.replace("\r\n", "\n").split('\n').map(|line| {
            let mut result = String::new();
            let mut col = 0;
            for ch in line.chars() {
                if ch == '\t' {
                    let spaces = 4 - col % 4;
                    result.extend(std::iter::repeat_n(' ', spaces));
                    col += spaces;
                } else {
                    result.push(if (' '..='~').contains(&ch) { ch } else { '?' });
                    col = if ch == '\r' { 0 } else { col + 1 };
                }
            }
            result
        }).collect();
        self.preview = Some((name, lines));
        self.message = if partial { "Showing first 16 KiB" } else { "" };
    }

    pub fn interact(&mut self, action: Key) -> bool {
        if self.preview.is_some() {
            match action {
                Key::Left | Key::Back => {
                    self.preview = None;
                    self.message = self.directory_message;
                }
                Key::Up => self.line = self.line.saturating_sub(1),
                Key::Down if !self.wrapped.is_empty() => self.line = (self.line + 1).min(self.wrapped.len() - 1),
                _ => {}
            }
        } else {
            match action {
                Key::Back => return false,
                Key::Left if self.path != Path::new("/") => self.directory(OsStr::new("..")),
                Key::Up => self.index = self.index.saturating_sub(1),
                Key::Down if !self.entries.is_empty() => self.index = (self.index + 1).min(self.entries.len() - 1),
                Key::Right | Key::Enter => if let Some(entry) = self.entries.get(self.index) {
                    let (name, kind) = (entry.name.clone(), entry.kind);
                    if kind == Kind::Directory { self.directory(&name); } else { self.read(name, kind); }
                },
                _ => {}
            }
        }
        true
    }

    pub fn body(&mut self, width: usize, height: usize) -> Body {
        if let Some((_, lines)) = &self.preview {
            if self.width != width {
                self.wrapped.clear();
                for line in lines {
                    if line.is_empty() { self.wrapped.push(String::new()); }
                    for part in line.as_bytes().chunks(width) {
                        self.wrapped.push(std::str::from_utf8(part).unwrap().to_owned());
                    }
                }
                self.width = width;
                self.line = self.line.min(self.wrapped.len().saturating_sub(1));
            }
            return Body::Preview(self.wrapped.iter().skip(self.line).take(height).cloned().collect());
        }
        let count = self.entries.len();
        let first = crate::state::viewport_start(self.index, count, 1, height);
        let rows = self.entries.iter().enumerate().skip(first).take(height).map(|(index, entry)| Row {
            name: clip(ascii(&display(&entry.name)), width), kind: entry.kind, selected: index == self.index,
        }).collect();
        Body::Directory { rows, first, count }
    }

    pub fn preview(&self) -> bool { self.preview.is_some() }
    pub fn location(&self, width: usize) -> String {
        let name = self.preview.as_ref().map_or(self.path.as_os_str(), |(name, _)| name.as_os_str());
        let label = ascii(&display(name));
        if label.len() <= width { label } else { format!("...{}", &label[label.len() - (width - 3)..]) }
    }
    pub fn status(&self) -> &'static str {
        if !self.message.is_empty() { self.message }
        else if self.preview.is_none() && self.entries.is_empty() { "Empty directory" }
        else { "" }
    }
}

fn fd_path(file: &File) -> PathBuf { PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd())) }
fn open_at(dir: &File, name: &OsStr, flags: i32) -> io::Result<File> {
    let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
    let fd = unsafe { linux::openat(dir.as_raw_fd(), name.as_ptr(), flags | linux::O_CLOEXEC) };
    linux::checked(fd)?;
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn display(name: &OsStr) -> String {
    // Match surrogateescape visibility: each undecodable byte occupies its own cell.
    let mut rest = name.as_bytes();
    let mut result = String::new();
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => { result.push_str(text); return result; }
            Err(error) => {
                let valid = error.valid_up_to();
                result.push_str(std::str::from_utf8(&rest[..valid]).unwrap());
                let invalid = error.error_len().unwrap_or(rest.len() - valid);
                result.extend(std::iter::repeat_n('\u{fffd}', invalid));
                rest = &rest[valid + invalid..];
            }
        }
    }
}

include!(env!("CZ_CASEFOLD"));
fn casefold(name: &str) -> String {
    let mut result = String::new();
    for ch in name.chars() {
        match FOLD.binary_search_by_key(&ch, |&(key, _)| key) {
            Ok(index) => result.push_str(FOLD[index].1),
            Err(_) => result.push(ch),
        }
    }
    result
}
