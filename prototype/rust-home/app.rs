//! Host side of the local, text-only CZAPP packet protocol.
use crate::linux;
use std::{fs::{self, File}, io::{self, Read, Write}, os::{fd::{AsRawFd, FromRawFd}, unix::{fs::{MetadataExt, PermissionsExt}, process::CommandExt}},
          path::PathBuf, process::{Child, Command, Stdio}, time::{Duration, Instant}};

const LIMIT: usize = 4096;
const ROOT: &str = "/usr/local/libexec/cardputer-zero-ui/apps";

unsafe extern "C" {
    fn shutdown(fd: i32, how: i32) -> i32;
    fn socketpair(domain: i32, kind: i32, protocol: i32, fds: *mut i32) -> i32;
    fn fcntl(fd: i32, command: i32, ...) -> i32;
    fn getpid() -> i32;
    fn getppid() -> i32;
    fn prctl(option: i32, arg: std::ffi::c_ulong, a: std::ffi::c_ulong, b: std::ffi::c_ulong, c: std::ffi::c_ulong) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum App { Files, Terminal, Store }

impl App {
    fn id(self) -> &'static str { match self { Self::Files => "files", Self::Terminal => "terminal", Self::Store => "store" } }
    fn executable(self) -> PathBuf {
        #[cfg(cz_test)]
        if let Some(path) = std::env::var_os("CZ_TEST_APPS_DIR") {
            return PathBuf::from(path).join(format!("cardputer-zero-{}", self.id()));
        }
        PathBuf::from(ROOT).join(format!("cardputer-zero-{}", self.id()))
    }
}

pub enum Event { Packet(String), Exit, Waiting }

pub struct Pane {
    app: App,
    child: Child,
    link: File,
    hello: bool,
    waiting_for_frame: bool,
    pub geometry: Option<(usize, usize, usize, usize, usize)>,
    deadline: Option<Instant>,
}

impl Pane {
    pub fn open(app: App) -> Result<Self, &'static str> {
        if unsafe { linux::geteuid() } == 0 { return Err("Apps require a non-root session"); }
        let path = app.executable();
        let meta = fs::symlink_metadata(&path).map_err(|_| "App is not installed")?;
        #[cfg(cz_test)]
        let fixture = std::env::var_os("CZ_TEST_APPS_DIR").is_some();
        #[cfg(not(cz_test))]
        let fixture = false;
        if !meta.is_file() || meta.permissions().mode() & 0o7022 != 0
            || (!fixture && meta.uid() != 0) {
            return Err("App installation is unsafe");
        }
        if !fixture && path.ancestors().skip(1).any(|parent| {
            !fs::symlink_metadata(parent).is_ok_and(|meta| {
                meta.is_dir() && meta.uid() == 0 && meta.permissions().mode() & 0o022 == 0
            })
        }) {
            return Err("App directory is unsafe");
        }
        let mut fd = [-1; 2];
        // SOCK_SEQPACKET guarantees frame boundaries and reports peer closure.
        linux::checked(unsafe { socketpair(1, 5 | 0x80000, 0, fd.as_mut_ptr()) })
            .map_err(|_| "Cannot open app channel")?;
        let link = unsafe { File::from_raw_fd(fd[0]) };
        let peer = unsafe { File::from_raw_fd(fd[1]) };
        let duplicate = linux::duplicate(peer.as_raw_fd()).map_err(|_| "Cannot duplicate app channel")?;
        linux::checked(unsafe { fcntl(link.as_raw_fd(), 4, 0x800_i32) })
            .map_err(|_| "Cannot configure app channel")?;
        let parent = unsafe { getpid() };
        let mut command = if !fixture && crate::updates::user_helper() {
            let mut command = Command::new(crate::updates::USER_HELPER);
            command.args(["launch-app", app.id()]);
            command
        } else { Command::new(path) };
        command.stdin(Stdio::from(peer)).stdout(Stdio::from(duplicate)).stderr(Stdio::null())
            .process_group(0)
            .env("HOME", crate::home_dir())
            .env_remove("LD_PRELOAD").env_remove("LD_LIBRARY_PATH").env_remove("LD_AUDIT");
        unsafe {
            command.pre_exec(move || {
                // Kill the app if the Shell is lost, including before exec.
                if prctl(1, 15, 0, 0, 0) != 0 || getppid() != parent { return Err(io::Error::from_raw_os_error(3)); }
                Ok(())
            });
        }
        let child = command.spawn().map_err(|_| "Cannot start app")?;
        Ok(Self { app, child, link, hello: false, waiting_for_frame: false, geometry: None, deadline: Some(Instant::now() + Duration::from_secs(2)) })
    }

    pub fn fd(&self) -> i32 { self.link.as_raw_fd() }
    pub fn deadline(&self) -> Option<Instant> { self.deadline }

    pub fn send(&mut self, packet: &[u8]) -> Result<(), &'static str> {
        if packet.len() <= 256 && self.link.write(packet).ok() == Some(packet.len()) {
            if self.app != App::Terminal || packet.first() == Some(&b'V') {
                self.waiting_for_frame = true;
                self.deadline = Some(Instant::now() + Duration::from_secs(2));
            }
            Ok(())
        }
        else { Err("App input channel unavailable") }
    }

    pub fn viewport(&mut self, geometry: (usize, usize, usize, usize, usize)) -> Result<(), &'static str> {
        if self.geometry != Some(geometry) {
            self.send(format!("V {} {} {} {} {}", geometry.0, geometry.1, geometry.2, geometry.3, geometry.4).as_bytes())?;
            self.geometry = Some(geometry);
        }
        Ok(())
    }

    pub fn receive(&mut self, grace_ms: u64) -> Result<Event, &'static str> {
        let end = Instant::now() + Duration::from_millis(grace_ms);
        loop {
            let mut buf = [0; LIMIT + 1];
            match self.link.read(&mut buf) {
                Ok(0) => return Err("App closed unexpectedly"),
                Ok(n) if n > LIMIT || !buf[..n].iter().all(|&b| b == b'\n' || (32..=126).contains(&b)) =>
                    return Err("Invalid app frame"),
                Ok(n) => {
                    let text = std::str::from_utf8(&buf[..n]).unwrap();
                    if !self.hello {
                        let mut fields = text.split(' ');
                        let good = fields.next() == Some("CZAPP") && fields.next() == Some("1")
                            && fields.next() == Some(self.app.id())
                            && fields.next().is_some_and(valid_version) && fields.next().is_none();
                        if !good { return Err("Incompatible app protocol or identity"); }
                        self.hello = true;
                        if !self.waiting_for_frame { self.deadline = None; }
                        continue;
                    }
                    self.waiting_for_frame = false;
                    self.deadline = None;
                    return Ok(if text == "X" { Event::Exit } else { Event::Packet(text.into()) });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if self.deadline.is_some_and(|due| Instant::now() >= due) { return Err("App did not start"); }
                    if grace_ms == 0 || !linux::wait([self.fd()], Some(end)).unwrap_or([false])[0] {
                        return Ok(Event::Waiting);
                    }
                }
                Err(_) => return Err("App connection lost"),
            }
        }
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        if self.app == App::Terminal {
            unsafe { shutdown(self.fd(), 2); }
            let end = Instant::now() + Duration::from_millis(225);
            while Instant::now() < end {
                if self.child.try_wait().is_ok_and(|result| result.is_some()) { return; }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        // Closing a failed child also closes any PTY master it owns.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn valid_version(s: &str) -> bool {
    let Some((major, minor)) = s.strip_suffix("-alpha").and_then(|v| v.split_once('.')) else { return false; };
    [major, minor].iter().all(|n| !n.is_empty() && n.len() <= 9
        && (n.len() == 1 || !n.starts_with('0')) && n.bytes().all(|b| b.is_ascii_digit()))
}
