//! Read-only udev identity check for the same two exact Cardputer V5 devices.
use std::{env, fs::{self, File}, io::Read, path::Path};

const DT: &[u8] = b"cardputerzero,st7789v_lcd";

fn bounded(path: &Path) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path).ok()?.take(4097).read_to_end(&mut data).ok()?;
    (data.len() <= 4096).then_some(data)
}

fn number(path: &Path, major: u32, minor: u32) -> bool {
    let Some(raw) = bounded(&path.join("dev")) else { return false; };
    let Ok(raw) = std::str::from_utf8(&raw) else { return false; };
    let Some((a, b)) = raw.trim().split_once(':') else { return false; };
    a.parse::<u32>() == Ok(major) && b.parse::<u32>() == Ok(minor)
}

fn framebuffer(entry: &Path, minor: u32, devices: &Path) -> bool {
    let Ok(device) = fs::canonicalize(entry.join("device")) else { return false; };
    device.ancestors().take_while(|&path| path != devices && path.starts_with(devices))
        .any(|parent| bounded(&parent.join("of_node/compatible"))
            .is_some_and(|raw| raw.split(|&b| b == 0).any(|value| value == DT)))
        && number(entry, 29, minor)
}

fn drm(entry: &Path, minor: u32, devices: &Path, spi: &Path, module: &Path) -> bool {
    let (Ok(device), Ok(spi)) = (fs::canonicalize(entry.join("device")), fs::canonicalize(spi))
        else { return false; };
    if device != spi || !device.starts_with(devices) || device.file_name() != Some("spi0.0".as_ref()) ||
        fs::canonicalize(device.join("driver/module")).ok().as_deref() != Some(module) {
        return false;
    }
    bounded(&device.join("of_node/compatible")).is_some_and(|raw| {
        let mut entries = raw.split(|&b| b == 0);
        entries.next() == Some(DT) && entries.next() == Some(b"panel-mipi-dbi-m5stack")
    }) && number(entry, 226, minor)
}

fn unique(limit: u32, matches: impl Fn(u32) -> bool) -> Option<u32> {
    let mut found = (0..limit).filter(|&minor| matches(minor));
    found.next().filter(|_| found.next().is_none())
}

fn event(args: &[String], sys: &Path) -> Option<&'static str> {
    let (is_drm, name, major, minor) = match args {
        [name, major, minor] => (false, name, major, minor),
        [mode, name, major, minor] if mode == "drm" => (true, name, major, minor),
        _ => return None,
    };
    let n = minor.parse::<u32>().ok()?;
    if *minor != n.to_string() { return None; }
    let devices = sys.join("devices");
    if is_drm {
        if n >= 64 || major != "226" || *name != format!("card{n}") { return None; }
        let root = sys.join("class/drm");
        let spi = sys.join("bus/spi/devices/spi0.0");
        let module = sys.join("module/panel_mipi_dbi_m");
        (unique(64, |i| drm(&root.join(format!("card{i}")), i, &devices, &spi, &module)) == Some(n))
            .then_some("cardputer-v5-drm")
    } else {
        if n >= 32 || major != "29" || *name != format!("fb{n}") { return None; }
        let root = sys.join("class/graphics");
        (unique(32, |i| framebuffer(&root.join(format!("fb{i}")), i, &devices)) == Some(n))
            .then_some("cardputer-v5-lcd")
    }
}

fn main() {
    let args: Option<Vec<String>> = env::args_os().skip(1).map(|arg| arg.into_string().ok()).collect();
    if let Some(result) = args.as_deref().and_then(|args| event(args, Path::new("/sys"))) {
        println!("{result}");
    } else {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn verifies_identity_and_rejects_other_events() -> std::io::Result<()> {
        let sys = env::temp_dir().join(format!("cz-policy-test-{}", std::process::id()));
        fs::create_dir(&sys)?;
        let result = (|| {
            let dev = sys.join("devices/soc/spi0.0");
            let fb = sys.join("class/graphics/fb2");
            let drm = sys.join("class/drm/card1");
            let module = sys.join("module/panel_mipi_dbi_m");
            for path in [dev.join("of_node"), dev.join("driver"), dev.join("child"), fb.clone(), drm.clone(),
                         module.clone(), sys.join("bus/spi/devices")] {
                fs::create_dir_all(path)?;
            }
            symlink(&dev, sys.join("bus/spi/devices/spi0.0"))?;
            symlink(&module, dev.join("driver/module"))?;
            symlink(&dev, drm.join("device"))?;
            symlink(dev.join("child"), fb.join("device"))?;
            fs::write(drm.join("dev"), "226:1\n")?;
            fs::write(fb.join("dev"), "29:2\n")?;
            let compat = dev.join("of_node/compatible");
            fs::write(&compat, b"cardputerzero,st7789v_lcd\0panel-mipi-dbi-m5stack\0")?;
            let check = |args: &[&str]| event(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(), &sys);
            assert_eq!(check(&["drm", "card1", "226", "1"]), Some("cardputer-v5-drm"));
            assert_eq!(check(&["fb2", "29", "2"]), Some("cardputer-v5-lcd"));
            for args in [&["drm", "card0", "226", "0"][..], &["drm", "card1", "29", "1"],
                         &["drm", "card1-HDMI-A-1", "226", "1"], &["fb02", "29", "02"],
                         &["fb2", "29", "3"], &["fb2", "13", "2"]] {
                assert_eq!(check(args), None, "{args:?}");
            }
            let second = sys.join("class/graphics/fb3");
            fs::create_dir(&second)?;
            fs::write(second.join("dev"), "29:3\n")?;
            symlink(&dev, second.join("device"))?;
            assert_eq!(check(&["fb2", "29", "2"]), None);
            fs::write(&compat, b"sitronix,st7789v\0panel-mipi-dbi-m5stack\0")?;
            assert_eq!(check(&["drm", "card1", "226", "1"]), None);
            assert_eq!(check(&["fb2", "29", "2"]), None);
            Ok(())
        })();
        fs::remove_dir_all(&sys)?;
        result
    }
}
