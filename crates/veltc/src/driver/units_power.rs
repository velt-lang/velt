//! Whether this machine runs on its battery, where nothing is made in the background
//! ([`super::units_background`]): asked only when something is about to be. A system that doesn't
//! say is taken to be on mains.

/// Not on battery, or why nothing is made.
pub(super) fn on_mains() -> Result<(), String> {
    match on_battery() {
        true => Err("the machine runs on its battery".into()),
        false => Ok(()),
    }
}

#[cfg(target_os = "linux")]
fn on_battery() -> bool {
    on_battery_in(std::path::Path::new("/sys/class/power_supply"))
}

/// Of the supplies the kernel lists in `dir`: a battery of the machine's own gives power, and none
/// from outside does. A mouse or a headset has a battery too, whose `scope` is `Device`.
#[cfg(any(target_os = "linux", test))]
fn on_battery_in(dir: &std::path::Path) -> bool {
    let mut battery = false;
    for supply in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let read = |name: &str| {
            let text = std::fs::read_to_string(supply.path().join(name));
            text.unwrap_or_default().trim().to_string()
        };
        if read("scope") == "Device" {
            continue;
        }
        if read("online") == "1" {
            return false;
        }
        battery |= read("type") == "Battery" && read("status") == "Discharging";
    }
    battery
}

#[cfg(target_os = "macos")]
fn on_battery() -> bool {
    let out = std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "ps"])
        .stdin(std::process::Stdio::null())
        .output();
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("'Battery Power'"))
}

#[cfg(windows)]
fn on_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is what the function writes. 0 says off line, 255 that it isn't known.
    (unsafe { GetSystemPowerStatus(&raw mut status) }) != 0 && status.ACLineStatus == 0
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn on_battery() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::on_battery_in;

    #[test]
    fn only_the_machine_s_own_battery_without_mains_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let supply = |name: &str, files: &[(&str, &str)]| {
            let dir = tmp.path().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for (file, text) in files {
                std::fs::write(dir.join(file), format!("{text}\n")).unwrap();
            }
        };
        assert!(!on_battery_in(&tmp.path().join("none")));
        supply(
            "hidpp_battery_0",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("status", "Discharging"),
            ],
        );
        assert!(!on_battery_in(tmp.path()), "a mouse");
        supply("BAT0", &[("type", "Battery"), ("status", "Discharging")]);
        supply("AC", &[("type", "Mains"), ("online", "0")]);
        assert!(on_battery_in(tmp.path()));
        supply("AC", &[("online", "1")]);
        assert!(!on_battery_in(tmp.path()));
        supply("AC", &[("online", "0")]);
        supply("BAT0", &[("status", "Full")]);
        assert!(!on_battery_in(tmp.path()));
    }
}
