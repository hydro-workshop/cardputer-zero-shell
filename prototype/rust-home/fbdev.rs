use crate::{kms::{Failure, Vt}, linux, pixel::{self, Pixel, W, H}, status::{invalid, value}};
use std::{ffi::c_void, fs::{self, File, OpenOptions}, io,
    os::{fd::AsRawFd, unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt}}, path::{Path, PathBuf},
    ptr::{self, NonNull}};

unsafe extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct Fixed {
    id: [u8; 16], mem: u64, length: u32, kind: u32, aux: u32, visual: u32,
    xstep: u16, ystep: u16, ywrap: u16, pitch: u32, mmio: u64, mmio_len: u32,
    accel: u32, capabilities: u16, reserved: [u16; 2],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Component { offset: u32, length: u32, reversed: u32 }
#[repr(C)]
#[derive(Default)]
struct Variable {
    w: u32, h: u32, virt_w: u32, virt_h: u32, x: u32, y: u32, bpp: u32, gray: u32,
    fields: [Component; 4], nonstd: u32, timing: [u32; 12], vmode: u32, rotate: u32,
    colorspace: u32, reserved: [u32; 4],
}
#[derive(Debug, PartialEq, Eq)]
struct Mode {
    bytes: usize, pitch: usize, start: usize, end: usize, direct: bool,
    offsets: [u32; 4], lengths: [u32; 4], virtual_size: (u32, u32), memory: u32,
}
impl Mode {
    fn read(fd: i32, number: u32) -> io::Result<Self> {
        let mut mapping = [1u32, 0];
        linux::update(fd, 0x460f, &mut mapping)?; // FBIOGET_CON2FBMAP
        if mapping != [1, number] { return Err(invalid("tty1 is not mapped to the verified framebuffer")); }
        let (mut fixed, mut var) = (Fixed::default(), Variable::default());
        linux::update(fd, 0x4602, &mut fixed)?;
        linux::update(fd, 0x4600, &mut var)?;
        Self::validate(&fixed, &var)
    }

    fn validate(fixed: &Fixed, var: &Variable) -> io::Result<Self> {
        if (var.w as usize, var.h as usize) != (W, H) || fixed.kind != 0 || fixed.visual != 2 ||
            var.gray != 0 || var.nonstd != 0 || var.vmode & 256 != 0 ||
            var.fields.iter().any(|p| p.length != 0 && p.reversed != 0) {
            return Err(invalid("framebuffer must be native packed 320x170 truecolor"));
        }
        let offsets = var.fields.map(|p| p.offset);
        let lengths = var.fields.map(|p| p.length);
        let direct = var.bpp == 16 && offsets[..3] == [11, 5, 0];
        let bytes = match var.bpp {
            16 if lengths == [5, 6, 5, 0] && (direct || offsets[..3] == [0, 5, 11]) => 2,
            32 if lengths[..3] == [8, 8, 8] && matches!(lengths[3], 0 | 8) => {
                let channels = if lengths[3] == 0 { &offsets[..3] } else { &offsets[..] };
                if channels.iter().enumerate().any(|(i, ch)| ![0, 8, 16, 24].contains(ch)
                                                   || channels[..i].contains(ch)) {
                    return Err(invalid("invalid 32-bit framebuffer channels"));
                }
                4
            }
            _ => return Err(invalid("unsupported framebuffer bitfields")),
        };
        let pitch = fixed.pitch as usize;
        let (x, y) = (var.x as usize, var.y as usize);
        if x + W > var.virt_w as usize || y + H > var.virt_h as usize || (x + W) * bytes > pitch ||
            pitch % bytes != 0 || pitch > fixed.length.min(4 * 1024 * 1024) as usize {
            return Err(invalid("invalid framebuffer dimensions or pitch"));
        }
        let start = y.checked_mul(pitch).and_then(|row| row.checked_add(x * bytes))
            .ok_or_else(|| invalid("invalid framebuffer offset"))?;
        let end = start.checked_add((H - 1) * pitch + W * bytes)
            .filter(|&end| end <= fixed.length.min(4 * 1024 * 1024) as usize)
            .ok_or_else(|| invalid("framebuffer memory is too short"))?;
        Ok(Self { bytes, pitch, start, end, direct, offsets, lengths,
            virtual_size: (var.virt_w, var.virt_h), memory: fixed.length })
    }

    fn copy(&self, frame: &Pixel, target: &mut [u8]) {
        if self.direct { pixel::copy(frame, &mut target[self.start..], self.pitch, 2); return; }
        for &[x, y, w, h] in &frame.damage {
            let (x, y, w, h) = (x as usize, y as usize, w as usize, h as usize);
            for row in y..y + h {
                let from = &frame.data[row * W + x..row * W + x + w];
                let start = self.start + row * self.pitch + x * self.bytes;
                let to = &mut target[start..start + w * self.bytes];
                for (&source, dest) in from.iter().zip(to.chunks_exact_mut(self.bytes)) {
                    if self.bytes == 2 {
                        let swapped = source >> 11 | source & 0x7e0 | (source & 31) << 11;
                        dest.copy_from_slice(&swapped.to_ne_bytes());
                    } else {
                        let [r, g, b] = pixel::rgb888(source);
                        let [red, green, blue, alpha] = self.offsets;
                        let a = if self.lengths[3] != 0 { 255 << alpha } else { 0 };
                        let packed = (u32::from(r) << red) | (u32::from(g) << green) | (u32::from(b) << blue) | a;
                        dest.copy_from_slice(&packed.to_ne_bytes());
                    }
                }
            }
        }
    }
}

fn identity(entry: &Path, n: u32) -> bool {
    let Ok(device) = fs::canonicalize(entry.join("device")) else { return false; };
    let devices = Path::new("/sys/devices");
    device.ancestors().take_while(|&parent| parent != devices && parent.starts_with(devices)).any(|parent| {
        fs::read(parent.join("of_node/compatible")).is_ok_and(|content| content.len() <= 4096 &&
            content.split(|&b| b == 0).any(|part| part == b"cardputerzero,st7789v_lcd"))
    }) && value(entry.join("dev")) == format!("29:{n}")
}

fn identify() -> io::Result<(PathBuf, u32)> {
    let mut nodes = (0..32).map(|n| (PathBuf::from(format!("/sys/class/graphics/fb{n}")), n))
        .filter(|(entry, number)| identity(entry, *number));
    nodes.next().filter(|_| nodes.next().is_none())
        .ok_or_else(|| invalid("expected one verified Cardputer V5 framebuffer"))
}

struct Buffer { file: File, address: NonNull<u8>, mode: Mode }
impl Buffer {
    fn open(entry: &Path, number: u32) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).custom_flags(linux::O_NOFOLLOW)
            .open(format!("/dev/fb{number}"))?;
        let info = file.metadata()?;
        if !info.file_type().is_char_device() || info.rdev() != ((29 << 8) | u64::from(number)) ||
            !identity(entry, number) {
            return Err(invalid("framebuffer identity changed during open"));
        }
        let fd = file.as_raw_fd();
        let mode = Mode::read(fd, number)?;
        let address = unsafe { mmap(ptr::null_mut(), mode.end, 3, 1, fd, 0) };
        if address as usize == usize::MAX { return Err(io::Error::last_os_error()); }
        let Some(address) = NonNull::new(address.cast()) else {
            unsafe { munmap(address, mode.end); }
            return Err(invalid("null framebuffer mapping"));
        };
        Ok(Self { file, address, mode })
    }
}
impl Drop for Buffer {
    fn drop(&mut self) { unsafe { munmap(self.address.as_ptr().cast(), self.mode.end); } }
}

pub struct Display { vt: Vt, number: u32, buffer: Buffer }
impl Display {
    pub fn open() -> Result<Self, Failure> {
        Vt::foreground()?;
        let (entry, number) = identify()?;
        let buffer = Buffer::open(&entry, number)?;
        let mut vt = Vt::new();
        if let Err(error) = vt.enter() {
            vt.close().map_err(Failure::Restore)?;
            return Err(error.into());
        }
        Ok(Self { vt, number, buffer })
    }
    pub fn active(&self) -> bool { self.vt.active() }
    pub fn present(&mut self, frame: &Pixel) -> io::Result<()> {
        if self.active() && !frame.damage.is_empty() {
            let target = unsafe { std::slice::from_raw_parts_mut(self.buffer.address.as_ptr(), self.buffer.mode.end) };
            self.buffer.mode.copy(frame, target);
        }
        Ok(())
    }
    pub fn switch(&mut self, signal: u8) -> Result<(), Failure> {
        if signal == linux::RELEASE && self.vt.active() {
            self.vt.text().and_then(|()| Vt::reply(1)).map_err(Failure::Restore)?;
        } else if signal == linux::ACQUIRE && !self.vt.active() {
            Vt::reply(2).map_err(Failure::Restore)?;
            let mode = Mode::read(self.buffer.file.as_raw_fd(), self.number)?;
            if mode != self.buffer.mode { return Err(invalid("framebuffer mode changed during VT switch").into()); }
            self.vt.graphics()?;
        }
        Ok(())
    }
    pub fn close(&mut self) -> io::Result<()> { self.vt.close() }
}
impl Drop for Display {
    fn drop(&mut self) { let _ = self.close(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verifies_abi_and_rejects_unsafe_surface() {
        use std::mem::{size_of, offset_of};
        assert_eq!(size_of::<Fixed>(), 80);
        assert_eq!(size_of::<Variable>(), 160);
        assert_eq!(offset_of!(Fixed, pitch), 48);
        let fixed = Fixed { length: 108800, visual: 2, pitch: 640, ..Fixed::default() };
        let mut var = Variable { w: 320, h: 170, virt_w: 320, virt_h: 170, bpp: 16,
            fields: [Component { offset: 11, length: 5, reversed: 0 },
                     Component { offset: 5, length: 6, reversed: 0 },
                     Component { offset: 0, length: 5, reversed: 0 }, Component::default()],
            ..Variable::default() };
        assert!(Mode::validate(&fixed, &var).unwrap().direct);
        var.x = 1;
        assert!(Mode::validate(&fixed, &var).is_err());
        var.x = 0;
        var.fields[0].reversed = 1;
        assert!(Mode::validate(&fixed, &var).is_err());
    }
}
