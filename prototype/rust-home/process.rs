//! Find the canonical tty1 UI and send SIGTERM through a pinned process fd.
use std::{env, fs::{self, File}, io::{self, Read}, os::{fd::{AsRawFd, FromRawFd, OwnedFd},
          unix::{ffi::OsStrExt, fs::{FileTypeExt, MetadataExt}}}, path::{Path, PathBuf}};

const UI: &str = "/usr/local/bin/cardputer-zero-ui";
const TTY1: &str = "/dev/tty1";
const SYS_PIDFD_OPEN: i64 = 434; // Linux AArch64
const SYS_PIDFD_SEND_SIGNAL: i64 = 424;
const SIGTERM: i32 = 15;

unsafe extern "C" {
    fn syscall(number: i64, ...) -> i64;
    fn getuid() -> u32;
    fn geteuid() -> u32;
    fn isatty(fd: i32) -> i32;
}

fn read_small(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn controlling_tty(process: &Path) -> io::Result<u32> {
    let stat = read_small(&process.join("stat"), 4096)?;
    let end = stat.iter().rposition(|&c| c == b')').ok_or(io::ErrorKind::InvalidData)?;
    let tty = stat[end + 1..].split(|b| b.is_ascii_whitespace()).filter(|s| !s.is_empty())
        .nth(4).ok_or(io::ErrorKind::InvalidData)?;
    let number: i32 = std::str::from_utf8(tty).map_err(io::Error::other)?
        .parse().map_err(io::Error::other)?;
    Ok(number as u32)
}

fn effective_uid(process: &Path) -> io::Result<u32> {
    let status = read_small(&process.join("status"), 8192)?;
    let uid = status.split(|&b| b == b'\n').find_map(|line| line.strip_prefix(b"Uid:"))
        .and_then(|line| line.split(|b| b.is_ascii_whitespace()).filter(|s| !s.is_empty()).nth(1))
        .ok_or(io::ErrorKind::InvalidData)?;
    std::str::from_utf8(uid).map_err(io::Error::other)?.parse().map_err(io::Error::other)
}

fn vt_number(tty: &Path) -> Option<u32> {
    let suffix = tty.to_str()?.strip_prefix("/dev/tty")?;
    let number = suffix.parse::<u32>().ok()?;
    ((2..=63).contains(&number) && suffix == number.to_string()).then_some(number)
}

fn caller(control: &Path) -> io::Result<PathBuf> {
    let input = fs::read_link(control.join("fd/0"))?;
    let output = fs::read_link(control.join("fd/1"))?;
    if input != output || unsafe { isatty(0) == 0 || isatty(1) == 0 } {
        return Err(io::Error::other("run from an interactive local VT other than tty1"));
    }
    Ok(input)
}

fn tty_device(tty: &Path) -> io::Result<u32> {
    let info = fs::metadata(tty)?;
    let encoded = info.rdev();
    if !info.file_type().is_char_device() || encoded > u32::MAX.into() {
        return Err(io::Error::other("not a Linux tty character device"));
    }
    Ok(encoded as u32)
}

fn matches(process: &Path, uid: u32, tty: &Path, device: u32, exe: &Path) -> bool {
    if effective_uid(process).ok() != Some(uid) || controlling_tty(process).ok() != Some(device) ||
        fs::read_link(process.join("exe")).ok().as_deref() != Some(exe) {
        return false;
    }
    let Ok(command) = read_small(&process.join("cmdline"), 4096) else { return false; };
    command.iter().position(|&b| b == 0).is_some_and(|end| &command[..end] == exe.as_os_str().as_bytes())
        && ["fd/0", "fd/1"].into_iter().all(|fd| fs::read_link(process.join(fd)).ok().as_deref() == Some(tty))
}

fn pin(pid: i32) -> io::Result<OwnedFd> {
    let fd = unsafe { syscall(SYS_PIDFD_OPEN, pid, 0_u32) };
    if fd < 0 { return Err(io::Error::last_os_error()); }
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

fn find(proc: &Path, uid: u32, tty: &Path, device: u32, exe: &Path) -> io::Result<Option<OwnedFd>> {
    let mut target = None;
    for entry in fs::read_dir(proc)?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|text| text.parse::<i32>().ok())
            .filter(|&pid| pid > 0) else { continue; };
        let process = entry.path();
        if !matches(&process, uid, tty, device, exe) { continue; }
        let fd = match pin(pid) {
            Ok(fd) => fd,
            Err(error) if error.raw_os_error() == Some(3) => continue, // exited
            Err(error) => return Err(error),
        };
        if !matches(&process, uid, tty, device, exe) { continue; }
        if target.is_some() { return Err(io::Error::other("more than one matching tty1 UI")); }
        target = Some(fd);
    }
    Ok(target)
}

fn stop() -> io::Result<bool> {
    let uid = unsafe { geteuid() };
    if uid == 0 || uid != unsafe { getuid() } {
        return Err(io::Error::other("use the same non-root account as the tty1 UI"));
    }
    if env::var_os("SSH_CONNECTION").is_some_and(|value| !value.is_empty()) {
        return Err(io::Error::other("run from an interactive local VT other than tty1"));
    }
    let proc = Path::new("/proc");
    let control = proc.join("self");
    let vt = caller(&control)?;
    let tty = PathBuf::from(TTY1);
    let exe = PathBuf::from(UI);

    // Equivalent PTYs and binary paths are accepted only in a separate fixture build.
    #[cfg(cz_test)]
    let (tty, exe, fixture_vt) = match (env::var_os("CZ_TEST_STOP_TTY"), env::var_os("CZ_TEST_STOP_EXE"),
                                       env::var_os("CZ_TEST_STOP_CALLER")) {
        (Some(tty), Some(exe), Some(caller)) => (tty.into(), exe.into(), Some(PathBuf::from(caller))),
        _ => (tty, exe, None),
    };
    #[cfg(not(cz_test))]
    let fixture_vt: Option<PathBuf> = None;

    let valid_vt = vt_number(&vt).is_some() || fixture_vt.as_ref() == Some(&vt);
    if !valid_vt || vt == tty || controlling_tty(&control)? != tty_device(&vt)? {
        return Err(io::Error::other("run from an interactive local VT other than tty1"));
    }
    let device = if fixture_vt.is_none() { (4 << 8) | 1 } else { tty_device(&tty)? };
    let Some(target) = find(proc, uid, &tty, device, &exe)? else { return Ok(false); };
    let result = unsafe {
        syscall(SYS_PIDFD_SEND_SIGNAL, target.as_raw_fd(), SIGTERM, std::ptr::null::<u8>(), 0_u32)
    };
    if result >= 0 { return Ok(true); }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(3) { Ok(false) } else { Err(error) }
}

fn main() {
    if !env::args_os().skip(1).eq([std::ffi::OsStr::new("stop")]) {
        eprintln!("Usage: cardputer-zero-ui-stop");
        std::process::exit(2);
    }
    match stop() {
        Ok(true) => println!("Requested graceful UI stop. Return to tty1 for its shell."),
        Ok(false) => {
            eprintln!("No matching Cardputer UI owned by your account on tty1.");
            std::process::exit(1);
        }
        Err(error) => {
            eprintln!("cardputer-zero-ui-stop: {error}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn local_vt_names_are_strict() {
        for good in ["/dev/tty2", "/dev/tty9", "/dev/tty10", "/dev/tty63"] {
            assert!(vt_number(Path::new(good)).is_some());
        }
        for bad in ["/dev/tty1", "/dev/tty01", "/dev/pts/4", "/dev/tty64", "/dev/tty+2", "/dev/tty02"] {
            assert!(vt_number(Path::new(bad)).is_none());
        }
    }

    #[test]
    fn exact_uid_tty_executable_and_argv() -> io::Result<()> {
        let path = env::temp_dir().join(format!("cz-process-test-{}", std::process::id()));
        fs::create_dir(&path)?;
        let result = (|| {
            fs::create_dir(path.join("fd"))?;
            // ')' and spaces in comm must not shift the tty_nr field.
            fs::write(path.join("stat"), b"42 (demo ) tool) S 1 2 3 1025 2")?;
            fs::write(path.join("status"), b"Name:\tcz\nUid:\t10\t1001\t1001\t1001\n")?;
            symlink(UI, path.join("exe"))?;
            symlink(TTY1, path.join("fd/0"))?;
            symlink(TTY1, path.join("fd/1"))?;
            fs::write(path.join("cmdline"), format!("{UI}\0--renderer\0ansi\0"))?;
            assert!(matches(&path, 1001, Path::new(TTY1), 1025, Path::new(UI)));
            assert!(!matches(&path, 1000, Path::new(TTY1), 1025, Path::new(UI)));
            assert!(!matches(&path, 1001, Path::new(TTY1), 1026, Path::new(UI)));
            assert!(!matches(&path, 1001, Path::new(TTY1), 1025, Path::new("/tmp/cardputer-zero-ui")));
            fs::write(path.join("cmdline"), b"cardputer-zero-ui\0")?;
            assert!(!matches(&path, 1001, Path::new(TTY1), 1025, Path::new(UI)));
            Ok(())
        })();
        fs::remove_dir_all(&path)?;
        result
    }
}
