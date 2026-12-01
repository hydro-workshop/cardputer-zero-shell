use std::{collections::BTreeMap, fs::{self, File}, io::{Read, self}, os::fd::{FromRawFd, OwnedFd, AsRawFd},
          path::Path};

pub fn value(path: impl AsRef<Path>) -> String {
    let mut text = String::new();
    if File::open(path).and_then(|f| f.take(4096).read_to_string(&mut text)).is_err() {
        return String::new();
    }
    text.trim().to_owned()
}

fn children(path: &str) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(path).into_iter().flatten().flatten()
        .filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.sort_unstable();
    names
}

#[repr(C)]
struct WirelessRequest { interface: [u8; 16], bytes: *mut u8, length: u16, flags: u16, pad: u32 }

fn network(interface: &str) -> String {
    if interface.len() >= 16 { return String::new(); }
    let socket = unsafe { crate::linux::socket(2, 2 | 0x80000, 0) }; // AF_INET, DGRAM | CLOEXEC
    if socket < 0 { return String::new(); }
    let fd = unsafe { OwnedFd::from_raw_fd(socket) };
    let mut bytes = [0; 33];
    let mut request = WirelessRequest {
        interface: [0; 16], bytes: bytes.as_mut_ptr(), length: 33, flags: 0, pad: 0,
    };
    request.interface[..interface.len()].copy_from_slice(interface.as_bytes());
    if crate::linux::update(fd.as_raw_fd(), 0x8B1B, &mut request).is_err() || request.flags == 0 {
        return String::new();
    }
    let bytes = &bytes[..usize::from(request.length).min(bytes.len())];
    bytes.strip_suffix(&[0]).unwrap_or(bytes).iter().map(|&b| {
        if (32..=126).contains(&b) { char::from(b) } else { '?' }
    }).collect::<String>().trim().to_owned()
}

pub struct Status { pub battery: String, pub wifi: &'static str, network: String, pub signal: String, pub uptime: String }
impl Status {
    pub fn demo() -> Self {
        Self { battery: "78%".to_owned(), wifi: "Connected", network: "Workshop WiFi".to_owned(),
               signal: "-54 dBm".to_owned(), uptime: "2h 14m".to_owned() }
    }
    pub fn unknown() -> Self {
        Self { battery: "--".to_owned(), wifi: "--", network: String::new(), signal: String::new(), uptime: "--".to_owned() }
    }
    pub fn collect() -> Self {
        let mut status = Self::unknown();
        for name in children("/sys/class/power_supply") {
            let path = Path::new("/sys/class/power_supply").join(name);
            if value(path.join("type")) != "Battery" { continue; }
            let capacity = value(path.join("capacity"));
            if capacity.parse::<u8>().is_ok_and(|n| n <= 100) &&
                capacity.bytes().all(|b| b.is_ascii_digit()) {
                status.battery = format!("{capacity}%");
                // The baseline also queries charging and uptime in the common collector.
                if value(path.join("status")) == "Charging" { status.battery.push_str(" +"); }
                break;
            }
        }
        let levels = value("/proc/net/wireless");
        let mut wireless = BTreeMap::new();
        for line in levels.lines().skip(2) {
            let Some((interface, metrics)) = line.split_once(':') else { continue; };
            let interface = interface.trim();
            if interface.is_empty() || interface.contains('/') || [".", ".."].contains(&interface) { continue; }
            let dbm = metrics.split_whitespace().nth(2)
                .and_then(|field| field.trim_end_matches('.').parse::<i8>().ok())
                .filter(|&n| (-127..0).contains(&n));
            wireless.insert(interface.to_owned(), dbm);
        }
        for interface in children("/sys/class/net") {
            let path = Path::new("/sys/class/net").join(&interface);
            if path.join("wireless").is_dir() || path.join("phy80211").exists() {
                wireless.entry(interface).or_insert(None);
            }
        }
        for (interface, dbm) in wireless {
            let path = Path::new("/sys/class/net").join(&interface);
            let carrier = value(path.join("carrier"));
            if carrier == "1" {
                status.wifi = "Connected";
                status.network = network(&interface);
                status.signal = dbm.map_or(String::new(), |n| format!("{n} dBm"));
                break;
            }
            if carrier == "0" || value(path.join("operstate")) == "down" { status.wifi = "Offline"; }
        }
        if let Some(minutes) = value("/proc/uptime").split_whitespace().next()
            .and_then(|raw| raw.parse::<f64>().ok()).map(|sec| sec as u64 / 60) {
            let (days, hours, mins) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
            status.uptime = if days == 0 { format!("{hours}h {mins:02}m") }
                            else { format!("{days}d {hours}h {mins:02}m") };
        }
        status
    }
    pub fn battery_percent(&self) -> &str { self.battery.strip_suffix(" +").unwrap_or(&self.battery) }
    pub fn name(&self, width: usize) -> String {
        let name = if self.network.is_empty() { self.wifi } else { &self.network };
        if name.len() <= width { name.to_owned() }
        else { format!("{}...", &name[..width.saturating_sub(3)]) }
    }
}

pub fn invalid(message: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidInput, message.into()) }
