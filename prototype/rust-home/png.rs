use crate::{linux::{O_PATH, O_NOFOLLOW, O_NONBLOCK}, pixel::{W, H, rgb888}};
use std::{fs::{File, OpenOptions}, io::{self, Write}, os::fd::AsRawFd, os::unix::fs::OpenOptionsExt, path::Path};

pub fn write(path: &Path, pixels: &[u16]) -> io::Result<()> {
    let mut out = open_output(path)?;
    out.set_len(0)?;
    let mut raw = Vec::with_capacity(H * (1 + W * 3));
    for row in pixels.chunks(W) {
        raw.push(0);
        raw.extend(row.iter().flat_map(|&p| rgb888(p)));
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        let length = block.len() as u16;
        zlib.push(u8::from(blocks.peek().is_none()));
        zlib.extend(length.to_le_bytes());
        zlib.extend((!length).to_le_bytes());
        zlib.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in raw { a = (a + u32::from(byte)) % 65521; b = (b + a) % 65521; }
    zlib.extend((b << 16 | a).to_be_bytes());
    let mut header = Vec::from((W as u32).to_be_bytes());
    header.extend((H as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    out.write_all(b"\x89PNG\r\n\x1a\n")?;
    chunk(&mut out, b"IHDR", &header)?;
    chunk(&mut out, b"IDAT", &zlib)?;
    chunk(&mut out, b"IEND", &[])
}

fn open_output(path: &Path) -> io::Result<File> {
    match OpenOptions::new().read(true).custom_flags(O_PATH | O_NOFOLLOW).open(path) {
        Ok(pinned) => {
            if !pinned.metadata()?.is_file() {
                return Err(io::Error::other("snapshot output must be a regular file"));
            }
            OpenOptions::new().write(true).custom_flags(O_NONBLOCK)
                .open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            OpenOptions::new().write(true).create_new(true).mode(0o644).open(path)
        }
        Err(err) => Err(err),
    }
}

fn chunk(out: &mut impl Write, name: &[u8; 4], data: &[u8]) -> io::Result<()> {
    let mut crc = !0_u32;
    for &byte in name.iter().chain(data) {
        crc ^= u32::from(byte);
        for _ in 0..8 { crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1)); }
    }
    out.write_all(&(data.len() as u32).to_be_bytes())?;
    out.write_all(name)?;
    out.write_all(data)?;
    out.write_all(&(!crc).to_be_bytes())
}
