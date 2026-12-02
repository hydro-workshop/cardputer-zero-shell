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
const POPUP_DELAY_NS: u64 = 500_000_000;
const POPUP_TICK_NS: u64 = 65_000_000;

pub struct GestureWatch {
    directory: File,
    watch: File,
    timestamp: u64,
    since: u64,
    pending: Option<(u64, u64)>,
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
        Ok(Self { directory, watch, timestamp: since, since, pending: None, owner })
    }

    pub fn fd(&self) -> i32 { self.watch.as_raw_fd() }

    pub fn clear(&mut self) {
        self.pending = None;
        self.since = linux::monotonic_ns();
    }

    pub fn popup(&self) -> (Option<u8>, Option<Duration>) {
        self.pending.map_or((None, None), |(begin, end)|
            popup_at(begin, end, linux::monotonic_ns()))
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

    pub fn ready(&mut self) -> bool {
        let mut events = [0; 8192];
        let Ok(n) = linux::bytes(self.fd(), &mut events) else { return false; };
        let mut offset = 0;
        let (mut completed, mut progress_changed) = (false, false);
        while offset + 16 <= n {
            let mask = u32::from_ne_bytes(events[offset + 4..offset + 8].try_into().unwrap());
            let size = u32::from_ne_bytes(events[offset + 12..offset + 16].try_into().unwrap()) as usize;
            offset += 16;
            if size > n - offset { break; }
            let name = events[offset..offset + size].split(|&b| b == 0).next();
            completed |= mask & MOVED_TO != 0 && name == Some(b"tab-hold");
            progress_changed |= mask & OVERFLOW != 0 || mask & MOVED_TO != 0 && name == Some(b"tab-progress");
            offset += size;
        }
        let now = linux::monotonic_ns();
        if progress_changed {
            self.pending = self.marker(c"tab-progress", 42).ok().flatten().and_then(|data| {
                let (begin, end) = data.split_once(' ')?;
                let (begin, end) = (decimal(begin)?, decimal(end)?);
                (begin >= self.since && begin <= now && now < end && end - begin <= MAX_HOLD_NS)
                    .then_some((begin, end))
            });
        }
        if completed {
            if let Some(timestamp) = self.marker(c"tab-hold", 21).ok().flatten().and_then(|s| decimal(&s)) {
                if timestamp > self.timestamp && timestamp <= now {
                    self.timestamp = timestamp;
                    self.pending = None;
                    return true;
                }
            }
        }
        false
    }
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
    fn popup_waits_half_a_second_without_extending_the_hold() {
        let begin = 1_000_000_000;
        let end = begin + 3_000_000_000;
        assert_eq!(popup_at(begin, end, begin), (None, Some(Duration::from_millis(500))));
        assert_eq!(popup_at(begin, end, begin + 499_999_999), (None, Some(Duration::from_nanos(1))));
        assert_eq!(popup_at(begin, end, begin + 500_000_000), (Some(84), Some(Duration::from_millis(65))));
        assert_eq!(popup_at(begin, end, end - 1), (Some(1), Some(Duration::from_nanos(1))));
        assert_eq!(popup_at(begin, end, end), (None, None));
        assert_eq!(popup_at(begin, begin + 400_000_000, begin), (None, None));
    }
}

fn decimal(s: &str) -> Option<u64> {
    s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok()).flatten()
}
fn trusted(meta: &std::fs::Metadata, owner: u32) -> bool { meta.uid() == owner && meta.mode() & 0o022 == 0 }
