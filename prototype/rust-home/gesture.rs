use crate::linux;
use std::{fs::{File, OpenOptions}, io::{self, Read}, os::{fd::{AsRawFd, FromRawFd}, unix::fs::{MetadataExt, OpenOptionsExt}},
          ffi::CString, path::PathBuf};

unsafe extern "C" {
    fn inotify_init1(flags: i32) -> i32;
    fn inotify_add_watch(fd: i32, path: *const std::ffi::c_char, mask: u32) -> i32;
}
const MOVED_TO: u32 = 0x80;

pub struct GestureWatch { directory: File, watch: File, timestamp: u64, owner: u32 }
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
        Ok(Self { directory, watch, timestamp: linux::monotonic_ns(), owner })
    }

    pub fn fd(&self) -> i32 { self.watch.as_raw_fd() }

    pub fn ready(&mut self) -> bool {
        let mut events = [0; 8192];
        let Ok(n) = linux::bytes(self.fd(), &mut events) else { return false; };
        let mut offset = 0;
        let mut changed = false;
        while offset + 16 <= n {
            let mask = u32::from_ne_bytes(events[offset + 4..offset + 8].try_into().unwrap());
            let size = u32::from_ne_bytes(events[offset + 12..offset + 16].try_into().unwrap()) as usize;
            offset += 16;
            if size > n - offset { break; }
            let name = &events[offset..offset + size];
            changed |= mask & MOVED_TO != 0 && name.split(|&b| b == 0).next() == Some(b"tab-hold");
            offset += size;
        }
        if !changed { return false; }
        let result = (|| -> io::Result<Option<u64>> {
            // Pin and inspect the marker before opening it for reading.
            let directory = self.directory.as_raw_fd();
            if !trusted(&self.directory.metadata()?, self.owner) { return Ok(None); }
            let fd = unsafe { linux::openat(directory, c"tab-hold".as_ptr(), linux::O_PATH | linux::O_NOFOLLOW | linux::O_CLOEXEC) };
            linux::checked(fd)?;
            let marker = unsafe { File::from_raw_fd(fd) };
            let meta = marker.metadata()?;
            if !meta.is_file() || !trusted(&meta, self.owner) || !(2..=21).contains(&meta.len()) {
                return Ok(None);
            }
            let mut data = String::new();
            OpenOptions::new().read(true).custom_flags(linux::O_NONBLOCK).open(format!("/proc/self/fd/{fd}"))?
                .take(22).read_to_string(&mut data)?;
            Ok(data.strip_suffix('\n').filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|s| s.parse().ok()))
        })();
        if let Ok(Some(timestamp)) = result {
            if timestamp > self.timestamp && timestamp <= linux::monotonic_ns() {
                self.timestamp = timestamp;
                return true;
            }
        }
        false
    }
}

fn trusted(meta: &std::fs::Metadata, owner: u32) -> bool { meta.uid() == owner && meta.mode() & 0o022 == 0 }
