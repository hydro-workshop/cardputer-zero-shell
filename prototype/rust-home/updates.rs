use std::{io::Read, os::fd::AsRawFd, process::{Child, Command, Stdio}};

const HELPER: &str = "/usr/local/bin/cardputer-zero-ui-update";

enum Status {
    Idle,
    Busy { child: Child, expected: Option<String> },
    Current,
    Available(String),
    Staged(String),
    Error(String),
}

pub struct Updates {
    status: Status,
    demo: bool,
}

impl Updates {
    pub fn new(demo: bool) -> Self {
        Self { status: Status::Idle, demo }
    }

    pub fn fd(&self) -> i32 {
        match &self.status {
            Status::Busy { child, .. } => child.stdout.as_ref().map_or(-1, AsRawFd::as_raw_fd),
            _ => -1,
        }
    }

    pub fn activate(&mut self) {
        let expected = match &self.status {
            Status::Busy { .. } => return,
            Status::Available(version) => Some(version.clone()),
            _ => None,
        };
        if self.demo {
            self.status = match expected {
                Some(version) => Status::Staged(version),
                None => Status::Available("1.99-alpha".into()),
            };
            return;
        }
        let program = std::ffi::OsString::from(HELPER);
        #[cfg(cz_test)]
        let program = std::env::var_os("CZ_TEST_UPDATE_HELPER").unwrap_or(program);
        let mut command = Command::new(program);
        command.env_clear().args([
            if expected.is_some() { "stage" } else { "check" },
            crate::VERSION.trim(),
        ]);
        if let Some(version) = &expected { command.arg(version); }
        self.status = match command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            Ok(child) => Status::Busy { child, expected },
            Err(_) => Status::Error("Updater helper unavailable".into()),
        };
    }

    pub fn complete(&mut self) {
        let Status::Busy { child, expected } = &mut self.status else { return; };
        let mut output = String::new();
        if let Some(pipe) = child.stdout.take() {
            let _ = pipe.take(256).read_to_string(&mut output);
        }
        let output = output.trim_end_matches('\n');
        self.status = if child.wait().is_ok_and(|status| status.success()) {
            match (output.split_once(' '), expected.as_deref()) {
                (None, None) if output == "CURRENT" => Status::Current,
                (Some(("AVAILABLE", version)), None) if !version.is_empty() && version.len() <= 25
                    && version.ends_with("-alpha")
                    && version[..version.len() - 6].bytes().all(|byte| byte.is_ascii_digit() || byte == b'.') =>
                    Status::Available(version.into()),
                (Some(("STAGED", version)), Some(expected)) if version == expected => Status::Staged(version.into()),
                _ => Status::Error("Unexpected updater response".into()),
            }
        } else {
            let error = if !output.is_empty() && output.len() <= 39
                && output.bytes().all(|byte| (32..=126).contains(&byte)) {
                output
            } else {
                "Update check or download failed"
            };
            Status::Error(error.into())
        };
    }

    pub fn rows(&self) -> Vec<String> {
        let first = format!("Installed {}", crate::VERSION.trim());
        let following = match &self.status {
            Status::Idle => vec!["Alpha release channel".into()],
            Status::Busy { expected: None, .. } => vec!["Checking GitHub...".into()],
            Status::Busy { expected: Some(version), .. } => vec![
                format!("Available {version}"), "Downloading and verifying...".into(),
            ],
            Status::Current => vec!["No newer supported alpha found".into()],
            Status::Available(version) => vec![format!("Available {version}"), "Signature verified".into()],
            Status::Staged(version) => vec![
                format!("Ready to install {version}"), "Switch to tty2 and sign in.".into(),
                "cd /usr/local/bin".into(), "sudo ./cardputer-zero-ui-update install".into(),
            ],
            Status::Error(error) => vec![error.clone()],
        };
        std::iter::once(first).chain(following).collect()
    }

    pub fn action(&self) -> Option<&'static str> {
        match self.status {
            Status::Busy { .. } => None,
            Status::Available(_) => Some("Download"),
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
