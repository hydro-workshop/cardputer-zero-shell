use crate::{linux, pixel::{self, H, W, Pixel}, status::invalid};
use std::{ffi::{CStr, c_char, c_void}, fs::{self, File, OpenOptions}, io,
    os::{fd::{AsRawFd, RawFd}, unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt}},
    path::Path, ptr::{self, NonNull}, time::{Duration, Instant}};

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
    fn free(pointer: *mut c_void);
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
}

struct Library(NonNull<c_void>);
impl Library {
    fn open(name: &CStr) -> io::Result<Self> {
        NonNull::new(unsafe { dlopen(name.as_ptr(), 2) }).map(Self)
            .ok_or_else(|| invalid(format!("missing {}", name.to_string_lossy())))
    }
    fn symbol(&self, name: &CStr) -> io::Result<NonNull<c_void>> {
        NonNull::new(unsafe { dlsym(self.0.as_ptr(), name.as_ptr()) })
            .ok_or_else(|| invalid(format!("missing {}", name.to_string_lossy())))
    }
}
impl Drop for Library {
    fn drop(&mut self) { unsafe { dlclose(self.0.as_ptr()); } }
}

// Each declaration below has the corresponding Linux libdrm or libsystemd ABI.
macro_rules! api {
    ($name:ident, $object:literal, { $($func:ident : ($($arg:ty),*) -> $ret:ty),+ $(,)? }) => {
        #[allow(non_snake_case)]
        struct $name { $( $func: unsafe extern "C" fn($($arg),*) -> $ret, )+ _library: Library }
        impl $name {
            fn open() -> io::Result<Self> {
                let lib = Library::open($object)?;
                Ok(Self {
                    $( $func: unsafe {
                        std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) -> $ret>(
                            lib.symbol(CStr::from_bytes_with_nul(concat!(stringify!($func), "\0").as_bytes()).unwrap())?.as_ptr())
                    }, )+
                    _library: lib,
                })
            }
        }
    }
}

api!(Logind, c"libsystemd.so.0", {
    sd_pid_get_session: (i32, *mut *mut c_char) -> i32,
    sd_session_get_seat: (*const c_char, *mut *mut c_char) -> i32,
    sd_session_get_uid: (*const c_char, *mut u32) -> i32,
    sd_session_get_vt: (*const c_char, *mut u32) -> i32,
    sd_session_is_remote: (*const c_char) -> i32,
    sd_session_is_active: (*const c_char) -> i32,
    sd_login_monitor_new: (*const c_char, *mut *mut c_void) -> i32,
    sd_login_monitor_get_fd: (*mut c_void) -> i32,
    sd_login_monitor_flush: (*mut c_void) -> i32,
    sd_login_monitor_unref: (*mut c_void) -> *mut c_void,
});

fn drm_checked(value: i32) -> io::Result<()> {
    if value < -1 { Err(io::Error::from_raw_os_error(-value)) } else { linux::checked(value) }
}

fn sd(value: i32) -> io::Result<i32> {
    if value < 0 { Err(io::Error::from_raw_os_error(-value)) } else { Ok(value) }
}
struct SdString(NonNull<c_char>);
impl SdString {
    fn get(call: impl FnOnce(*mut *mut c_char) -> i32) -> io::Result<Self> {
        let mut output = ptr::null_mut();
        sd(call(&mut output))?;
        NonNull::new(output).map(Self).ok_or_else(|| invalid("empty logind result"))
    }
    fn ptr(&self) -> *const c_char { self.0.as_ptr() }
}
impl Drop for SdString {
    fn drop(&mut self) { unsafe { free(self.0.as_ptr().cast()); } }
}

struct Seat { api: Logind, session: SdString, monitor: NonNull<c_void> }
impl Seat {
    fn watch() -> io::Result<Self> {
        let api = Logind::open()?;
        unsafe {
            let session = SdString::get(|out| (api.sd_pid_get_session)(0, out))?;
            let seat = SdString::get(|out| (api.sd_session_get_seat)(session.ptr(), out))?;
            let (mut uid, mut vt) = (0, 0);
            sd((api.sd_session_get_uid)(session.ptr(), &mut uid))?;
            sd((api.sd_session_get_vt)(session.ptr(), &mut vt))?;
            if uid != linux::getuid() || vt != 1 || CStr::from_ptr(seat.ptr()) != c"seat0" ||
                sd((api.sd_session_is_remote)(session.ptr()))? != 0 {
                return Err(invalid("requires a local tty1 session on seat0"));
            }
            let mut monitor = ptr::null_mut();
            sd((api.sd_login_monitor_new)(ptr::null(), &mut monitor))?;
            let monitor = NonNull::new(monitor).ok_or_else(|| invalid("empty logind monitor"))?;
            Ok(Self { api, session, monitor })
        }
    }
    fn active(&self) -> io::Result<bool> {
        Ok(sd(unsafe { (self.api.sd_session_is_active)(self.session.ptr()) })? != 0)
    }
    fn fd(&self) -> io::Result<i32> {
        sd(unsafe { (self.api.sd_login_monitor_get_fd)(self.monitor.as_ptr()) })
    }
    fn flush(&self) -> io::Result<i32> {
        sd(unsafe { (self.api.sd_login_monitor_flush)(self.monitor.as_ptr()) })
    }
}
impl Drop for Seat {
    fn drop(&mut self) { unsafe { (self.api.sd_login_monitor_unref)(self.monitor.as_ptr()); } }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Mode {
    clock: u32, hdisplay: u16, hs: [u16; 4], vdisplay: u16, vs: [u16; 4],
    refresh: u32, flags: u32, kind: u32, name: [u8; 32],
}
impl Mode {
    fn native(self) -> bool { usize::from(self.hdisplay) == W && usize::from(self.vdisplay) == H }
}
#[repr(C)]
struct Resources {
    n_fbs: i32, fbs: *const u32, n_crtcs: i32, crtcs: *const u32,
    n_connectors: i32, connectors: *const u32,
}
#[repr(C)]
struct Connector {
    id: u32, encoder: u32, kind: u32, kind_id: u32, connected: i32,
    mm_width: u32, mm_height: u32, subpixel: i32, n_modes: i32, modes: *const Mode,
}
#[repr(C)]
struct Encoder { id: u32, kind: u32, crtc: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Crtc { id: u32, fb: u32, x: u32, y: u32, w: u32, h: u32, valid: i32, mode: Mode }
#[repr(C)]
struct Clip { x1: u16, y1: u16, x2: u16, y2: u16 }
#[repr(C)]
#[derive(Default)]
struct Dumb { height: u32, width: u32, bpp: u32, flags: u32, handle: u32, pitch: u32, size: u64 }
#[repr(C)]
struct Map { handle: u32, pad: u32, offset: u64 }

api!(Drm, c"libdrm.so.2", {
    drmModeGetResources: (i32) -> *mut Resources,
    drmModeFreeResources: (*mut Resources) -> (),
    drmModeGetConnectorCurrent: (i32, u32) -> *mut Connector,
    drmModeFreeConnector: (*mut Connector) -> (),
    drmModeGetEncoder: (i32, u32) -> *mut Encoder,
    drmModeFreeEncoder: (*mut Encoder) -> (),
    drmModeGetCrtc: (i32, u32) -> *mut Crtc,
    drmModeFreeCrtc: (*mut Crtc) -> (),
    drmModeSetCrtc: (i32, u32, u32, u32, u32, *const u32, i32, *const Mode) -> i32,
    drmModeAddFB2: (i32, u32, u32, u32, *const u32, *const u32, *const u32, *mut u32, u32) -> i32,
    drmModeRmFB: (i32, u32) -> i32,
    drmModeDirtyFB: (i32, u32, *const Clip, u32) -> i32,
    drmSetMaster: (i32) -> i32,
});

struct Resource<T>(NonNull<T>, unsafe extern "C" fn(*mut T));
impl<T> Resource<T> {
    fn new(raw: *mut T, free: unsafe extern "C" fn(*mut T)) -> io::Result<Self> {
        NonNull::new(raw).map(|p| Self(p, free)).ok_or_else(io::Error::last_os_error)
    }
    fn get(&self) -> &T { unsafe { self.0.as_ref() } }
}
impl<T> Drop for Resource<T> {
    fn drop(&mut self) { unsafe { (self.1)(self.0.as_ptr()); } }
}

fn mode(drm: &Drm, fd: RawFd) -> io::Result<(u32, Mode, Crtc)> {
    unsafe {
        let res = Resource::new((drm.drmModeGetResources)(fd), drm.drmModeFreeResources)?;
        let res = res.get();
        if res.n_crtcs != 1 || res.n_connectors != 1 || res.crtcs.is_null() || res.connectors.is_null() {
            return Err(invalid("expected one SPI connector and CRTC"));
        }
        let (crtc, connector) = (*res.crtcs, *res.connectors);
        let panel = Resource::new((drm.drmModeGetConnectorCurrent)(fd, connector), drm.drmModeFreeConnector)?;
        let panel = panel.get();
        if panel.kind != 19 || panel.connected != 1 || panel.encoder == 0 ||
            !(1..=32).contains(&panel.n_modes) || panel.modes.is_null() {
            return Err(invalid("unexpected SPI connector or mode list"));
        }
        let mut matches = std::slice::from_raw_parts(panel.modes, panel.n_modes as usize)
            .iter().copied().filter(|mode| mode.native());
        let native = matches.next().filter(|_| matches.next().is_none())
            .ok_or_else(|| invalid("expected one native 320x170 mode"))?;
        let route = Resource::new((drm.drmModeGetEncoder)(fd, panel.encoder), drm.drmModeFreeEncoder)?;
        let original = *Resource::new((drm.drmModeGetCrtc)(fd, crtc), drm.drmModeFreeCrtc)?.get();
        if route.get().crtc != crtc || original.valid == 0 || original.fb == 0 || !original.mode.native() {
            return Err(invalid("requires restorable 320x170 console scanout"));
        }
        Ok((connector, native, original))
    }
}

fn compatible(value: &[u8]) -> bool {
    let mut fields = value.split(|&b| b == 0);
    value.len() <= 4096 && fields.next() == Some(b"cardputerzero,st7789v_lcd") &&
        fields.next() == Some(b"panel-mipi-dbi-m5stack")
}

fn identify(entry: &Path, number: u32) -> bool {
    let Ok(spi) = fs::canonicalize("/sys/bus/spi/devices/spi0.0") else { return false; };
    if !spi.starts_with("/sys/devices") || spi.file_name().and_then(|n| n.to_str()) != Some("spi0.0") ||
        fs::canonicalize(entry.join("device")).ok().as_ref() != Some(&spi) ||
        fs::canonicalize(spi.join("driver/module")).ok().as_deref() != Some(Path::new("/sys/module/panel_mipi_dbi_m")) {
        return false;
    }
    let Ok(compat) = fs::read(spi.join("of_node/compatible")) else { return false; };
    compatible(&compat) && crate::status::value(entry.join("dev")) == format!("226:{number}")
}

fn panel() -> io::Result<u32> {
    let class = Path::new("/sys/class/drm");
    let mut matching = (0..64).filter(|n| identify(&class.join(format!("card{n}")), *n));
    let n = matching.next().filter(|_| matching.next().is_none())
        .ok_or_else(|| invalid("expected one verified Cardputer V5 SPI DRM card"))?;
    let name = format!("card{n}");
    let connector = format!("{name}-SPI-1");
    let mut entries = fs::read_dir(class)?.filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&format!("{name}-")));
    let entry = entries.next().filter(|_| entries.next().is_none())
        .ok_or_else(|| invalid("expected sole Cardputer SPI connector"))?;
    if entry.file_name() != connector.as_str() ||
        fs::canonicalize(entry.path())?.parent() != Some(fs::canonicalize(class.join(name))?.as_path()) ||
        crate::status::value(entry.path().join("status")) != "connected" {
        return Err(invalid("SPI connector does not belong to the verified panel"));
    }
    Ok(n)
}

struct Scanout {
    drm: Drm, file: File, connector: u32, mode: Mode, saved: Crtc, changed: bool,
    dumb: Dumb, fb: u32, mapping: Option<NonNull<u8>>, bytes: usize,
}
impl Scanout {
    fn open(number: u32) -> io::Result<Self> {
        let drm = Drm::open()?;
        let file = OpenOptions::new().read(true).write(true).custom_flags(linux::O_NOFOLLOW)
            .open(format!("/dev/dri/card{number}"))?; // O_NOFOLLOW
        let info = file.metadata()?;
        if !info.file_type().is_char_device() || info.rdev() != (226 << 8) | u64::from(number)
            || panel()? != number {
            return Err(invalid("DRM device identity changed during open"));
        }
        let fd = file.as_raw_fd();
        drm_checked(unsafe { (drm.drmSetMaster)(fd) })?;
        let (connector, mode, saved) = mode(&drm, fd)?;
        let mut result = Self { drm, file, connector, mode, saved, changed: false,
            dumb: Dumb::default(), fb: 0, mapping: None, bytes: 2 };
        if result.buffer(2).is_err() {
            result.destroy_buffer();
            result.buffer(4)?;
        }
        Ok(result)
    }

    fn buffer(&mut self, bytes: usize) -> io::Result<()> {
        self.bytes = bytes;
        let fd = self.file.as_raw_fd();
        self.dumb = Dumb { height: H as u32, width: W as u32, bpp: (8 * bytes) as u32, ..Dumb::default() };
        linux::update(fd, 0xc02064b2, &mut self.dumb)?; // CREATE_DUMB
        let size = self.dumb.size;
        let pitch = self.dumb.pitch as usize;
        if self.dumb.handle == 0 || pitch < W * bytes || pitch % bytes != 0 ||
            size > 4 * 1024 * 1024 || (pitch as u64) * H as u64 > size {
            return Err(invalid("invalid KMS pitch or allocation"));
        }
        let format = if bytes == 2 { *b"RG16" } else { *b"XR24" };
        drm_checked(unsafe {
            (self.drm.drmModeAddFB2)(fd, W as u32, H as u32, u32::from_le_bytes(format),
                [self.dumb.handle, 0, 0, 0].as_ptr(), [self.dumb.pitch, 0, 0, 0].as_ptr(),
                [0; 4].as_ptr(), &mut self.fb, 0)
        })?;
        let mut map = Map { handle: self.dumb.handle, pad: 0, offset: 0 };
        linux::update(fd, 0xc01064b3, &mut map)?; // MAP_DUMB
        let offset = i64::try_from(map.offset).map_err(|_| invalid("invalid mapping offset"))?;
        let addr = unsafe { mmap(ptr::null_mut(), size as usize, 3, 1, fd, offset) };
        if addr as usize == usize::MAX { return Err(io::Error::last_os_error()); }
        self.mapping = NonNull::new(addr.cast());
        if self.mapping.is_none() {
            unsafe { munmap(addr, size as usize); }
            return Err(invalid("null KMS mapping"));
        }
        Ok(())
    }

    fn destroy_buffer(&mut self) {
        let fd = self.file.as_raw_fd();
        if let Some(map) = self.mapping.take() { unsafe { munmap(map.as_ptr().cast(), self.dumb.size as usize); } }
        if self.fb != 0 { unsafe { (self.drm.drmModeRmFB)(fd, self.fb); } self.fb = 0; }
        if self.dumb.handle != 0 {
            let _ = linux::update(fd, 0xc00464b4, &mut self.dumb.handle); // DESTROY_DUMB
            self.dumb.handle = 0;
        }
    }

    fn start(&mut self) -> io::Result<()> {
        drm_checked(unsafe { (self.drm.drmModeSetCrtc)(self.file.as_raw_fd(), self.saved.id, self.fb,
            0, 0, &self.connector, 1, &self.mode) })?;
        self.changed = true;
        Ok(())
    }

    fn restore(&mut self) -> io::Result<()> {
        if !self.changed { return Ok(()); }
        self.changed = false;
        drm_checked(unsafe { (self.drm.drmModeSetCrtc)(self.file.as_raw_fd(), self.saved.id, self.saved.fb,
            self.saved.x, self.saved.y, &self.connector, 1, &self.saved.mode) })
    }

    fn present(&mut self, frame: &Pixel) -> io::Result<()> {
        if frame.damage.is_empty() { return Ok(()); }
        let Some(map) = self.mapping else { return Err(invalid("no scanout mapping")); };
        let target = unsafe { std::slice::from_raw_parts_mut(map.as_ptr(), self.dumb.size as usize) };
        pixel::copy(frame, target, self.dumb.pitch as usize, self.bytes);
        let clips: Vec<Clip> = frame.damage.iter().map(|&[x, y, w, h]| Clip {
            x1: x, y1: y, x2: x + w, y2: y + h,
        }).collect();
        drm_checked(unsafe {
            (self.drm.drmModeDirtyFB)(self.file.as_raw_fd(), self.fb, clips.as_ptr(), clips.len() as u32)
        })
    }
}
impl Drop for Scanout {
    fn drop(&mut self) { let _ = self.restore(); self.destroy_buffer(); }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VtMode { mode: u8, wait: u8, release: i16, acquire: i16, force: i16 }
pub struct Vt { saved: Option<VtMode>, graphics: bool }
impl Vt {
    pub fn new() -> Self { Self { saved: None, graphics: false } }
    pub fn active(&self) -> bool { self.graphics }
    pub fn foreground() -> io::Result<()> {
        let mut state = [0_u16; 3];
        linux::update(0, 0x5603, &mut state)?; // VT_GETSTATE
        if state[0] != 1 || unsafe { linux::tcgetpgrp(0) != linux::getpgrp() } {
            return Err(invalid("requires active foreground tty1"));
        }
        Ok(())
    }
    pub fn enter(&mut self) -> io::Result<()> {
        Self::foreground()?;
        let mut old = VtMode::default();
        let mut kd = -1_i32;
        linux::update(0, 0x5601, &mut old)?;
        linux::update(0, 0x4b3b, &mut kd)?;
        if old.mode != 0 || kd != 0 { return Err(invalid("tty1 is already owned or in graphics mode")); }
        let mut mode = VtMode { mode: 1, release: linux::RELEASE.into(), acquire: linux::ACQUIRE.into(),
                                ..VtMode::default() };
        linux::update(0, 0x5602, &mut mode)?;
        self.saved = Some(old);
        self.graphics()
    }
    pub fn graphics(&mut self) -> io::Result<()> {
        Self::foreground()?;
        linux::checked(unsafe { linux::ioctl(0, 0x4b3a, 1_i32) })?;
        self.graphics = true;
        Ok(())
    }
    pub fn text(&mut self) -> io::Result<()> {
        if self.graphics {
            linux::checked(unsafe { linux::ioctl(0, 0x4b3a, 0_i32) })?;
            self.graphics = false;
        }
        Ok(())
    }
    pub fn reply(value: i32) -> io::Result<()> {
        linux::checked(unsafe { linux::ioctl(0, 0x5605, value) })
    }
    pub fn close(&mut self) -> io::Result<()> {
        self.text()?;
        if let Some(mut old) = self.saved {
            let queued = Self::reply(1);
            linux::update(0, 0x5602, &mut old)?;
            self.saved = None;
            if let Err(error) = queued {
                if error.raw_os_error() != Some(22) { return Err(error); }
            }
        }
        Ok(())
    }
}

pub enum Failure { Unavailable(io::Error), Restore(io::Error) }
impl From<io::Error> for Failure { fn from(error: io::Error) -> Self { Self::Unavailable(error) } }

pub struct Display { vt: Vt, scanout: Option<Scanout> }
impl Display {
    fn acquire() -> io::Result<Scanout> {
        let number = panel()?;
        let seat = Seat::watch()?;
        let fd = seat.fd()?;
        let deadline = Instant::now() + Duration::from_millis(2500);
        let mut backoff = Duration::from_millis(25);
        loop {
            let failure = if seat.active()? {
                match Scanout::open(number) {
                    Ok(scanout) => return Ok(scanout),
                    Err(error) if matches!(error.raw_os_error(), Some(1 | 11 | 13 | 16)) => Some(error),
                    Err(error) => return Err(error),
                }
            } else { None };
            let now = Instant::now();
            if now >= deadline { return Err(failure.unwrap_or_else(|| invalid("local tty1 session stayed inactive"))); }
            let next = if failure.is_some() { deadline.min(now + backoff) } else { deadline };
            let [changed] = linux::wait([fd], Some(next))?;
            if changed { seat.flush()?; }
            if failure.is_some() { backoff = (backoff * 2).min(Duration::from_millis(400)); }
        }
    }
    pub fn open(console: bool) -> Result<Self, Failure> {
        if !console || !linux::tty1(0) || !linux::tty1(1) ||
            unsafe { linux::getuid() == 0 || linux::geteuid() != linux::getuid() } ||
            std::env::var("CARDPUTER_UI_TTY1_SESSION").as_deref() != Ok("1") {
            return Err(invalid("requires the unprivileged authenticated tty1 login profile").into());
        }
        Vt::foreground()?;
        let mut display = Self { vt: Vt { saved: None, graphics: false }, scanout: Some(Self::acquire()?) };
        let result = display.vt.enter().and_then(|()| display.scanout.as_mut().unwrap().start());
        if let Err(error) = result { display.close().map_err(Failure::Restore)?; return Err(error.into()); }
        Ok(display)
    }
    pub fn active(&self) -> bool { self.vt.graphics }
    pub fn present(&mut self, frame: &Pixel) -> io::Result<()> {
        if let Some(scanout) = &mut self.scanout { scanout.present(frame)?; }
        Ok(())
    }
    fn release(&mut self) -> io::Result<()> {
        self.scanout.take().map_or(Ok(()), |mut scanout| scanout.restore())
    }
    pub fn switch(&mut self, signal: u8) -> Result<(), Failure> {
        if signal == linux::RELEASE && self.vt.graphics {
            let result = self.release();
            self.vt.text().and_then(|()| Vt::reply(1)).map_err(Failure::Restore)?;
            result.map_err(Failure::Restore)?;
        } else if signal == linux::ACQUIRE && !self.vt.graphics {
            Vt::reply(2).map_err(Failure::Restore)?;
            Vt::foreground()?;
            self.scanout = Some(Self::acquire()?);
            self.vt.graphics()?;
            self.scanout.as_mut().unwrap().start()?;
        }
        Ok(())
    }
    pub fn close(&mut self) -> io::Result<()> {
        let scanout = self.release();
        self.vt.close()?;
        scanout
    }
}
impl Drop for Display {
    fn drop(&mut self) { let _ = self.close(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn panel_binding_rejects_generic_and_similar_devices() {
        assert!(compatible(b"cardputerzero,st7789v_lcd\0panel-mipi-dbi-m5stack\0"));
        assert!(!compatible(b"sitronix,st7789v\0panel-mipi-dbi-m5stack\0"));
        assert!(!compatible(b"cardputerzero,st7789v_lcd-other\0panel-mipi-dbi-m5stack\0"));
        assert!(!compatible(b"panel-mipi-dbi-m5stack\0cardputerzero,st7789v_lcd\0"));
    }

    #[test]
    fn linux_abi_structures_and_versioned_symbols() {
        assert_eq!(size_of::<Mode>(), 68);
        assert_eq!(offset_of!(Connector, modes), 40);
        assert_eq!(offset_of!(Crtc, mode), 28);
        assert_eq!(size_of::<Dumb>(), 32);
        assert_eq!(offset_of!(Map, offset), 8);
        assert_eq!(size_of::<VtMode>(), 8);
        assert_eq!(size_of::<Clip>(), 8);
        assert!(Drm::open().is_ok());
        assert!(Logind::open().is_ok());
    }
}
