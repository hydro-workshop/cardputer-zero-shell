use std::{ffi::{CStr, CString, OsStr, c_char, c_long, c_ulong, c_void}, os::unix::ffi::OsStrExt, path::PathBuf, io, os::fd::{AsRawFd, FromRawFd, OwnedFd},
          ptr::NonNull, sync::atomic::{AtomicI32, Ordering}, time::Instant};

pub const RELEASE: u8 = 10;
pub const ACQUIRE: u8 = 12;
pub const RESIZE: u8 = 28;

// AArch64 Linux uses the asm-generic flag values with arm64 overrides.
pub const O_NONBLOCK: i32 = 0x800;
pub const O_DIRECTORY: i32 = 0x4000;
pub const O_NOFOLLOW: i32 = 0x8000;
pub const O_CLOEXEC: i32 = 0x80000;
pub const O_PATH: i32 = 0x200000;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Termios {
    input: u32, output: u32, control: u32, local: u32, line: u8, keys: [u8; 32],
    input_speed: u32, output_speed: u32,
}

#[repr(C)]
struct PollFd { fd: i32, events: i16, ready: i16 }
#[repr(C)]
#[derive(Default)]
struct Tm { fields: [i32; 9], offset: c_long, zone: *const c_char }

unsafe extern "C" {
    pub fn ioctl(fd: i32, request: c_ulong, ...) -> i32;
    fn fcntl(fd: i32, command: i32, ...) -> i32;
    pub fn openat(fd: i32, name: *const c_char, flags: i32, ...) -> i32;
    pub fn getuid() -> u32;
    pub fn geteuid() -> u32;
    pub fn getpgrp() -> i32;
    pub fn tcgetpgrp(fd: i32) -> i32;
    pub fn tcflush(fd: i32, queue: i32) -> i32;
    pub fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
    fn tcgetattr(fd: i32, term: *mut Termios) -> i32;
    fn tcsetattr(fd: i32, action: i32, term: *const Termios) -> i32;
    fn ttyname_r(fd: i32, name: *mut u8, len: usize) -> i32;
    fn read(fd: i32, data: *mut c_void, len: usize) -> isize;
    fn write(fd: i32, data: *const c_void, len: usize) -> isize;
    fn poll(fds: *mut PollFd, count: c_ulong, millis: i32) -> i32;
    fn pipe2(fds: *mut i32, flags: i32) -> i32;
    fn signal(number: i32, handler: usize) -> usize;
    fn __errno_location() -> *mut i32;
    fn time(result: *mut c_long) -> c_long;
    fn gmtime_r(value: *const c_long, result: *mut Tm) -> *mut Tm;
    fn localtime_r(value: *const c_long, result: *mut Tm) -> *mut Tm;
    fn strftime(data: *mut u8, size: usize, format: *const c_char, time: *const Tm) -> usize;
}

pub fn checked(result: i32) -> io::Result<()> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
pub fn duplicate(fd: i32) -> io::Result<std::fs::File> {
    let copy = unsafe { fcntl(fd, 1030, 3_i32) }; // F_DUPFD_CLOEXEC
    checked(copy)?;
    Ok(unsafe { std::fs::File::from_raw_fd(copy) })
}
pub fn update<T>(fd: i32, request: c_ulong, value: &mut T) -> io::Result<()> {
    checked(unsafe { ioctl(fd, request, value as *mut T) })
}
pub fn tty1(fd: i32) -> bool {
    let mut name = [0; 256];
    if unsafe { ttyname_r(fd, name.as_mut_ptr(), name.len()) } != 0 { return false; }
    let tty = unsafe { CStr::from_ptr(name.as_ptr().cast()) }.to_bytes();
    #[cfg(cz_test)]
    if let Some(test) = std::env::var_os("CZ_TEST_TTY") { return tty == test.as_bytes(); }
    tty == b"/dev/tty1"
}
pub fn size() -> io::Result<(usize, usize)> {
    let mut dimensions = [0_u16; 4];
    update(1, 0x5413, &mut dimensions)?;
    Ok((dimensions[1].into(), dimensions[0].into()))
}
pub fn bytes(fd: i32, output: &mut [u8]) -> io::Result<usize> {
    let result = unsafe { read(fd, output.as_mut_ptr().cast(), output.len()) };
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result as usize) }
}

pub struct Terminal { original: Termios, shell: Termios, captured: bool }
impl Terminal {
    pub fn enter(managed: bool) -> io::Result<Self> {
        let mut original = Termios::default();
        checked(unsafe { tcgetattr(0, &mut original) })?;
        let mut raw = original;
        raw.input &= !0x400; // IXON
        raw.local &= !(0x2 | 0x8 | 0x8000); // ICANON, ECHO, IEXTEN
        if managed { raw.local &= !1; } // ISIG
        raw.keys[10] = 0; // VSUSP
        raw.keys[6] = 1; // VMIN
        raw.keys[5] = 0; // VTIME
        checked(unsafe { tcsetattr(0, 2, &raw) })?;
        Ok(Self { original, shell: raw, captured: false })
    }

    pub fn authentication(&mut self, enabled: bool) -> io::Result<()> {
        let mut mode = if enabled { self.original } else { self.shell };
        if enabled {
            mode.input &= !0x400; // IXON
            // Start canonical with signals enabled and echo disabled. Only polkit reads the tty.
            mode.local = (mode.local | 0x2 | 1) & !(0x8 | 0x10 | 0x20 | 0x40 | 0x80);
            mode.keys[0] = 3; // VINTR, Ctrl+C
            mode.keys[1] = 0; // VQUIT
            mode.keys[10] = 0; // VSUSP
        }
        checked(unsafe { tcsetattr(0, 2, &mode) })?;
        self.captured = false;
        Ok(())
    }

    pub fn capture(&mut self, capture: bool) -> io::Result<()> {
        if self.captured == capture { return Ok(()); }
        let mut mode = self.shell;
        if capture {
            mode.input &= !(0x40 | 0x80 | 0x100); // INLCR, IGNCR, ICRNL
            mode.local &= !1; // ISIG; deliver Ctrl-C and other keys to the child PTY
        }
        checked(unsafe { tcsetattr(0, 0, &mode) })?;
        self.captured = capture;
        Ok(())
    }
}
impl Drop for Terminal {
    fn drop(&mut self) { unsafe { tcsetattr(0, 2, &self.original); } }
}

static SIGNAL_OUT: AtomicI32 = AtomicI32::new(-1);
extern "C" fn wake(number: i32) {
    let byte = number as u8;
    let fd = SIGNAL_OUT.load(Ordering::Relaxed);
    unsafe {
        let errno = __errno_location();
        let saved = *errno;
        write(fd, (&raw const byte).cast(), 1);
        *errno = saved;
    }
}
pub struct Signals { input: OwnedFd, _output: OwnedFd, handlers: Vec<(i32, usize)> }
impl Signals {
    pub fn open() -> io::Result<Self> {
        let mut pipe = [-1; 2];
        checked(unsafe { pipe2(pipe.as_mut_ptr(), O_NONBLOCK | O_CLOEXEC) })?; // NONBLOCK | CLOEXEC
        let mut signals = Self { input: unsafe { OwnedFd::from_raw_fd(pipe[0]) },
                                 _output: unsafe { OwnedFd::from_raw_fd(pipe[1]) }, handlers: Vec::new() };
        SIGNAL_OUT.store(pipe[1], Ordering::Relaxed);
        for number in [1, 2, 3, 15, 20, RELEASE, ACQUIRE, RESIZE] {
            let previous = unsafe { signal(number.into(), wake as *const () as usize) };
            if previous == usize::MAX { return Err(io::Error::last_os_error()); }
            signals.handlers.push((number.into(), previous));
        }
        Ok(signals)
    }
    pub fn fd(&self) -> i32 { self.input.as_raw_fd() }
}
impl Drop for Signals {
    fn drop(&mut self) {
        for &(number, previous) in &self.handlers { unsafe { signal(number, previous); } }
        SIGNAL_OUT.store(-1, Ordering::Relaxed);
    }
}

pub fn wait<const N: usize>(fds: [i32; N], due: Option<Instant>) -> io::Result<[bool; N]> {
    let mut poll_fds = fds.map(|fd| PollFd { fd, events: 1, ready: 0 });
    loop {
        let millis = due.map_or(-1, |end| {
            end.saturating_duration_since(Instant::now()).as_nanos()
                .div_ceil(1_000_000).min(i32::MAX as u128) as i32
        });
        if unsafe { poll(poll_fds.as_mut_ptr(), N as c_ulong, millis) } >= 0 {
            return Ok(poll_fds.map(|fd| fd.ready != 0));
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted { return Err(error); }
    }
}

#[link(name = "libglib-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn g_time_zone_new_identifier(name: *const c_char) -> *mut c_void;
    fn g_time_zone_find_interval(zone: *mut c_void, kind: i32, time: i64) -> i32;
    fn g_time_zone_get_offset(zone: *mut c_void, interval: i32) -> i32;
    fn g_time_zone_unref(zone: *mut c_void);
}

pub struct ClockZone(NonNull<c_void>);
impl ClockZone {
    pub fn new(name: &str) -> Option<Self> {
        let name = CString::new(name).ok()?;
        NonNull::new(unsafe { g_time_zone_new_identifier(name.as_ptr()) }).map(Self)
    }

    fn offset(&self, seconds: i64) -> i64 {
        // G_TIME_TYPE_UNIVERSAL. A Unix timestamp also disambiguates DST transitions.
        let interval = unsafe { g_time_zone_find_interval(self.0.as_ptr(), 2, seconds) };
        if interval < 0 { 0 } else { unsafe { g_time_zone_get_offset(self.0.as_ptr(), interval) }.into() }
    }
}
impl Drop for ClockZone {
    fn drop(&mut self) { unsafe { g_time_zone_unref(self.0.as_ptr()); } }
}

pub fn clock(demo: bool, twelve: bool, zone: Option<&ClockZone>) -> (String, String, String, String, String) {
    let mut tm = Tm::default();
    let mut now = 1_737_425_700;
    unsafe {
        if !demo { time(&mut now); }
        if let Some(zone) = zone {
            gmtime_r(&(now + zone.offset(now)), &mut tm);
        } else if demo { gmtime_r(&now, &mut tm); }
        else { localtime_r(&now, &mut tm); }
    }
    let format = |code: &std::ffi::CStr| {
        let mut buf = [0; 48];
        let n = unsafe { strftime(buf.as_mut_ptr(), buf.len(), code.as_ptr(), &tm) };
        String::from_utf8_lossy(&buf[..n]).into_owned()
    };
    let short = if twelve { format(c"%I:%M") } else { format(c"%H:%M") };
    let home = if twelve { format(c"%I:%M %p") } else { short.clone() };
    let lock_date = if twelve { format(c"%a  %d %b %Y  %p") } else { format(c"%a  %d %b %Y") };
    (home, format(c"%d %b %Y"), short, lock_date, format(c"%a, %-d %b"))
}

#[repr(C)]
struct Timespec { seconds: c_long, nanos: c_long }
#[repr(C)]
struct Passwd {
    name: *const c_char, passwd: *const c_char, uid: u32, gid: u32,
    gecos: *const c_char, dir: *const c_char, shell: *const c_char,
}
unsafe extern "C" {
    fn clock_gettime(clock: i32, output: *mut Timespec) -> i32;
    fn getpwuid(uid: u32) -> *const Passwd;
}
pub fn monotonic_ns() -> u64 {
    let mut time = Timespec { seconds: 0, nanos: 0 };
    if unsafe { clock_gettime(1, &mut time) } == 0 {
        time.seconds as u64 * 1_000_000_000 + time.nanos as u64
    } else { 0 }
}
pub fn passwd_home() -> PathBuf {
    let info = unsafe { getpwuid(getuid()) };
    if info.is_null() { return "/".into(); }
    let dir = unsafe { (*info).dir };
    if dir.is_null() { return "/".into(); }
    PathBuf::from(OsStr::from_bytes(unsafe { CStr::from_ptr(dir) }.to_bytes()))
}
