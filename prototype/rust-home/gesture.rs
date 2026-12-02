use crate::linux;
use std::{fs::{File, OpenOptions}, io::{self, Read}, os::{fd::{AsRawFd, FromRawFd}, unix::fs::{MetadataExt, OpenOptionsExt}},
          ffi::{CStr, CString}, path::PathBuf, time::Duration};

unsafe extern "C" {
    fn inotify_init1(flags: i32) -> i32;
    fn inotify_add_watch(fd: i32, path: *const std::ffi::c_char, mask: u32) -> i32;
}
const MOVED_TO: u32 = 0x80;
const OVERFLOW: u32 = 0x4000;
const MAX_HOLD_NS: u64 = 10_000_000_000;
const POPUP_DELAY_NS: u64 = 300_000_000;
const ESC_HOLD_NS: u64 = 3_000_000_000;
const POPUP_TICK_NS: u64 = 65_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hold { Tab, Escape }
impl Hold {
    pub fn title(self) -> &'static str {
        match self { Self::Tab => "Hold Tab to lock", Self::Escape => "Hold Esc to exit" }
    }
}

pub struct GestureWatch {
    directory: File,
    watch: File,
    timestamp: u64,
    since: u64,
    pending: Option<(u64, u64)>,
    escape_since: u64,
    escape_timestamp: u64,
    escape_pending: Option<(u64, u64)>,
    escape_available: bool,
    owner: u32,
}
impl GestureWatch {
    pub fn open() -> io::Result<Self> {
        #[cfg(cz_test)]
        let (path, owner) = match std::env::var_os("CZ_TEST_GESTURE") {
            Some(path) => (PathBuf::from(path), unsafe { linux::geteuid() }),
            None => (PathBuf::from("/run/cardputer-gestures"), 0),
        };
        #[cfg(not(cz_test))]
        let (path, owner) = (PathBuf::from("/run/cardputer-gestures"), 0);
        let directory = OpenOptions::new().read(true).custom_flags(linux::O_DIRECTORY | linux::O_NOFOLLOW).open(path)?;
        let meta = directory.metadata()?;
        if !meta.is_dir() || !trusted(&meta, owner) { return Err(io::Error::other("untrusted gesture directory")); }
        let fd = unsafe { inotify_init1(linux::O_NONBLOCK | linux::O_CLOEXEC) };
        linux::checked(fd)?;
        let watch = unsafe { File::from_raw_fd(fd) };
        let path = CString::new(format!("/proc/self/fd/{}", directory.as_raw_fd())).unwrap();
        linux::checked(unsafe { inotify_add_watch(fd, path.as_ptr(), MOVED_TO) })?;
        let since = linux::monotonic_ns();
        let mut result = Self { directory, watch, timestamp: since, since, pending: None,
                                escape_since: since, escape_timestamp: since, escape_pending: None,
                                escape_available: false, owner };
        result.escape_available = result.marker(c"esc-progress", 42).ok().flatten().is_some();
        Ok(result)
    }

    pub fn fd(&self) -> i32 { self.watch.as_raw_fd() }

    pub fn clear(&mut self) {
        self.pending = None;
        self.since = linux::monotonic_ns();
        self.clear_escape();
    }

    pub fn clear_escape(&mut self) {
        self.escape_pending = None;
        self.escape_since = linux::monotonic_ns();
    }

    pub fn escape_available(&self) -> bool { self.escape_available }

    pub fn popup(&self, in_app: bool) -> (Option<(Hold, u8)>, Option<Duration>) {
        let now = linux::monotonic_ns();
        let (tab, tab_due) = self.pending.map_or((None, None), |(begin, end)| popup_at(begin, end, now));
        let (esc, esc_due) = self.escape_pending.filter(|_| in_app)
            .map_or((None, None), |(begin, end)| popup_at(begin, end, now));
        let hold = tab.map(|n| (Hold::Tab, n)).or_else(|| esc.map(|n| (Hold::Escape, n)));
        (hold, tab_due.into_iter().chain(esc_due).min())
    }

    fn marker(&self, name: &CStr, maximum: u64) -> io::Result<Option<String>> {
        let directory = self.directory.as_raw_fd();
        if !trusted(&self.directory.metadata()?, self.owner) { return Ok(None); }
        let fd = unsafe { linux::openat(directory, name.as_ptr(), linux::O_PATH | linux::O_NOFOLLOW | linux::O_CLOEXEC) };
        linux::checked(fd)?;
        let marker = unsafe { File::from_raw_fd(fd) };
        let meta = marker.metadata()?;
        if !meta.is_file() || !trusted(&meta, self.owner) || !(2..=maximum).contains(&meta.len()) {
            return Ok(None);
        }
        let mut data = String::new();
        OpenOptions::new().read(true).custom_flags(linux::O_NONBLOCK).open(format!("/proc/self/fd/{fd}"))?
            .take(maximum + 1).read_to_string(&mut data)?;
        if data.len() as u64 > maximum { return Ok(None); }
        Ok(data.strip_suffix('\n').map(str::to_owned))
    }

    fn read_progress(&self, name: &CStr, since: u64, now: u64) -> Option<(u64, u64)> {
        let (begin, end) = pair(&self.marker(name, 42).ok().flatten()?)?;
        (begin >= since && begin <= now && now < end && end - begin <= MAX_HOLD_NS)
            .then_some((begin, end))
    }

    pub fn ready(&mut self, in_app: bool) -> Option<Hold> {
        let mut events = [0; 8192];
        let n = linux::bytes(self.fd(), &mut events).ok()?;
        let mut offset = 0;
        let (mut completed, mut progress_changed) = (false, false);
        let (mut esc_completed, mut esc_changed) = (false, false);
        while offset + 16 <= n {
            let mask = u32::from_ne_bytes(events[offset + 4..offset + 8].try_into().unwrap());
            let size = u32::from_ne_bytes(events[offset + 12..offset + 16].try_into().unwrap()) as usize;
            offset += 16;
            if size > n - offset { break; }
            let name = events[offset..offset + size].split(|&b| b == 0).next();
            completed |= mask & MOVED_TO != 0 && name == Some(b"tab-hold");
            progress_changed |= mask & OVERFLOW != 0 || mask & MOVED_TO != 0 && name == Some(b"tab-progress");
            esc_completed |= mask & MOVED_TO != 0 && name == Some(b"esc-hold");
            esc_changed |= mask & OVERFLOW != 0 || mask & MOVED_TO != 0 && name == Some(b"esc-progress");
            offset += size;
        }
        let now = linux::monotonic_ns();
        if progress_changed { self.pending = self.read_progress(c"tab-progress", self.since, now); }
        if esc_changed {
            self.escape_available = self.marker(c"esc-progress", 42).ok().flatten().is_some();
            self.escape_pending = in_app.then(|| self.read_progress(c"esc-progress", self.escape_since, now)).flatten();
        }
        if completed {
            if let Some(timestamp) = self.marker(c"tab-hold", 21).ok().flatten().and_then(|s| decimal(&s)) {
                if timestamp > self.timestamp && timestamp <= now {
                    self.timestamp = timestamp;
                    self.pending = None;
                    return Some(Hold::Tab);
                }
            }
        }
        if in_app && self.escape_available && esc_completed {
            if let Some((begin, end)) = self.marker(c"esc-hold", 42).ok().flatten().and_then(|s| pair(&s)) {
                if valid_escape(begin, end, self.escape_since, self.escape_timestamp, now) {
                    self.escape_timestamp = end;
                    self.escape_pending = None;
                    return Some(Hold::Escape);
                }
            }
        }
        None
    }
}

fn pair(data: &str) -> Option<(u64, u64)> {
    let (begin, end) = data.split_once(' ')?;
    Some((decimal(begin)?, decimal(end)?))
}

fn valid_escape(begin: u64, end: u64, since: u64, prior: u64, now: u64) -> bool {
    begin >= since && end > prior && end <= now
        && end.checked_sub(begin).is_some_and(|hold| (ESC_HOLD_NS..=MAX_HOLD_NS).contains(&hold))
}

fn popup_at(begin: u64, end: u64, now: u64) -> (Option<u8>, Option<Duration>) {
    if now < begin || now >= end || end - begin <= POPUP_DELAY_NS {
        return (None, None);
    }
    let elapsed = now - begin;
    if elapsed < POPUP_DELAY_NS {
        return (None, Some(Duration::from_nanos(POPUP_DELAY_NS - elapsed)));
    }
    let remaining = end - now;
    (Some((remaining * 100).div_ceil(end - begin) as u8),
     Some(Duration::from_nanos(remaining.min(POPUP_TICK_NS))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_completion_requires_a_new_continuous_hold_inside_the_app() {
        let (begin, end) = (100, ESC_HOLD_NS + 100);
        assert!(valid_escape(begin, end, begin, 0, end));
        assert!(!valid_escape(begin, end - 1, begin, 0, end));
        assert!(!valid_escape(begin, end, begin + 1, 0, end));
        assert!(!valid_escape(begin, end, begin, end, end));
        assert!(!valid_escape(begin, end, begin, 0, end - 1));
    }

    #[test]
    fn popup_waits_300_ms_without_extending_the_hold() {
        let begin = 1_000_000_000;
        let end = begin + 3_000_000_000;
        assert_eq!(popup_at(begin, end, begin), (None, Some(Duration::from_millis(300))));
        assert_eq!(popup_at(begin, end, begin + 299_999_999), (None, Some(Duration::from_nanos(1))));
        assert_eq!(popup_at(begin, end, begin + 300_000_000), (Some(90), Some(Duration::from_millis(65))));
        assert_eq!(popup_at(begin, end, end - 1), (Some(1), Some(Duration::from_nanos(1))));
        assert_eq!(popup_at(begin, end, end), (None, None));
        assert_eq!(popup_at(begin, begin + 200_000_000, begin), (None, None));
    }
}

fn decimal(s: &str) -> Option<u64> {
    s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok()).flatten()
}
fn trusted(meta: &std::fs::Metadata, owner: u32) -> bool { meta.uid() == owner && meta.mode() & 0o022 == 0 }
