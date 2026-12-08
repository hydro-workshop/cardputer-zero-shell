use std::{io::Read, os::{fd::AsRawFd, unix::fs::MetadataExt}, process::{Child, Command, Stdio}};

#[cfg(cz_test)]
const HELPER: &str = "/usr/local/bin/cardputer-zero-ui-update";
pub const USER_HELPER: &str = "/usr/local/bin/cardputer-zero-user-update";

pub fn user_helper() -> bool {
    std::fs::symlink_metadata(USER_HELPER).is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o7022 == 0)
}

enum Operation { Check, Download(String), Install(String) }
enum Status {
    Idle,
    Busy { child: Child, operation: Operation },
    Current,
    Available(String),
    Staged(String),
    Restart,
    Error(String),
}

pub struct Updates {
    status: Status,
    demo: bool,
    in_ui: bool,
}

impl Updates {
    pub fn new(demo: bool) -> Self { Self { status: Status::Idle, demo, in_ui: false } }

    pub fn enable(&mut self, managed: bool) {
        self.in_ui = managed && user_helper() &&
            std::env::var_os("CARDPUTER_UPDATE_SUPERVISED").as_deref() == Some(std::ffi::OsStr::new("1"));
        #[cfg(cz_test)]
        { self.in_ui |= std::env::var_os("CZ_TEST_USER_UPDATE_HELPER").is_some(); }
    }
    pub fn restart(&self) -> bool { matches!(self.status, Status::Restart) }

    pub fn fd(&self) -> i32 {
        match &self.status {
            Status::Busy { child, .. } => child.stdout.as_ref().map_or(-1, AsRawFd::as_raw_fd),
            _ => -1,
        }
    }

    pub fn activate(&mut self) {
        let operation = match &self.status {
            Status::Busy { .. } | Status::Restart => return,
            Status::Available(v) => Operation::Download(v.clone()),
            Status::Staged(v) if self.in_ui => Operation::Install(v.clone()),
            _ => Operation::Check,
        };
        if self.demo {
            self.status = match operation {
                Operation::Download(v) => Status::Staged(v),
                Operation::Install(_) => Status::Restart,
                Operation::Check => Status::Available("1.99-alpha".into()),
            };
            return;
        }
        #[cfg(cz_test)]
        let program = std::ffi::OsString::from(if matches!(&operation, Operation::Install(_)) { USER_HELPER } else { HELPER });
        #[cfg(cz_test)]
        let program = std::env::var_os(if matches!(&operation, Operation::Install(_)) {
            "CZ_TEST_USER_UPDATE_HELPER"
        } else { "CZ_TEST_UPDATE_HELPER" }).unwrap_or(program);
        #[cfg(cz_test)]
        let mut command = Command::new(program);
        #[cfg(not(cz_test))]
        let mut command = if matches!(&operation, Operation::Install(_)) {
            Command::new(USER_HELPER)
        } else {
            // The signed OTA ELF carries the network helper. Previous installs
            // can update it without replacing their root-owned installer.
            let mut python = Command::new("/usr/bin/python3");
            python.args(["-IB", "-c", include_str!("../../bin/cardputer-zero-ui-update")]);
            python
        };
        command.env_clear();
        let current = crate::VERSION.trim();
        match &operation {
            Operation::Check => command.args(["check", current]),
            Operation::Download(v) => command.args(["stage", current, v]),
            Operation::Install(v) => command.args(["install-shell", v]),
        };
        self.status = match command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            Ok(child) => Status::Busy { child, operation },
            Err(_) => Status::Error("Updater helper unavailable".into()),
        };
    }

    pub fn complete(&mut self) {
        let Status::Busy { child, operation } = &mut self.status else { return; };
        let mut output = String::new();
        if let Some(pipe) = child.stdout.take() { let _ = pipe.take(256).read_to_string(&mut output); }
        let output = output.trim_end_matches('\n');
        self.status = if child.wait().is_ok_and(|status| status.success()) {
            match (output.split_once(' '), operation) {
                (None, Operation::Check) if output == "CURRENT" => Status::Current,
                (Some(("AVAILABLE", v)), Operation::Check) if v.len() <= 25 && v.strip_suffix("-alpha")
                    .is_some_and(|n| n.split_once('.').is_some_and(|(a,b)| [a,b].iter()
                    .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit())))) => Status::Available(v.into()),
                (Some(("STAGED", v)), Operation::Download(expected)) if v == expected => Status::Staged(v.into()),
                (Some(("INSTALLED", v)), Operation::Install(expected)) if v == expected => Status::Restart,
                _ => Status::Error("Unexpected updater response".into()),
            }
        } else {
            let error = if !output.is_empty() && output.len() <= 39 && output.bytes().all(|b| (32..=126).contains(&b)) {
                output
            } else if matches!(operation, Operation::Install(_)) { "Install failed; current Shell kept" }
            else { "Update check or download failed" };
            Status::Error(error.into())
        };
    }

    pub fn rows(&self) -> Vec<String> {
        let first = format!("Installed {}", crate::VERSION.trim());
        let following = match &self.status {
            Status::Idle => Vec::new(),
            Status::Busy { operation: Operation::Check, .. } => vec!["Checking GitHub...".into()],
            Status::Busy { operation: Operation::Download(v), .. } => vec![
                format!("Available {v}"), "Downloading and verifying...".into(),
            ],
            Status::Busy { operation: Operation::Install(_), .. } => vec!["Installing verified update...".into()],
            Status::Restart => vec!["Restarting Shell...".into()],
            Status::Current => vec!["You're already on the latest version.".into()],
            Status::Available(v) => vec![format!("Available {v}"), "Signature verified".into()],
            Status::Staged(v) if self.in_ui => vec![format!("Ready to install {v}"), "Install for your account.".into()],
            Status::Staged(v) => vec![
                format!("Ready to install {v}"), "Switch to tty2 and sign in.".into(),
                "cd /usr/local/bin".into(), "sudo ./cardputer-zero-ui-update install".into(),
            ],
            Status::Error(error) => vec![error.clone()],
        };
        std::iter::once(first).chain(following).collect()
    }

    pub fn action(&self) -> Option<&'static str> {
        match &self.status {
            Status::Busy { .. } | Status::Restart => None,
            Status::Available(_) => Some("Download"),
            Status::Staged(_) if self.in_ui => Some("Install"),
            _ => Some("Check"),
        }
    }
}

impl Drop for Updates {
    fn drop(&mut self) {
        if let Status::Busy { child, .. } = &mut self.status {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
