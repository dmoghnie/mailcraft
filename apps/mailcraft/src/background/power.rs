//! On battery, or in Low Power Mode, the background process does only what comes due
//! (`Session::set_low_power`): the work done ahead of need (summaries' texts and search indexes
//! made ready before any search, search by meaning's passes through a model) waits until the
//! computer is plugged in again. Where the power comes from is looked at every
//! [`LOOK_EVERY`] on a thread of its own, which sleeps between looks.
//!
//! On a Mac, the system's `pmset` says it (its `batt` report, and the `powermode` or
//! `lowpowermode` setting in use); on Linux, `/sys/class/power_supply` and the ACPI platform
//! profile. Elsewhere, and where it can't be told, it counts as plugged in.

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
use std::io::Read;
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How often where the power comes from is looked at.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(300);
/// The most of a report read (pmset's, a power supply's file).
#[cfg(any(test, unix))]
const SAID_MOST: u64 = 64 * 1024;

/// Whether `pmset -g batt`'s report says the computer draws from its battery (`None`: it
/// doesn't say).
#[cfg(any(test, target_os = "macos"))]
pub(super) fn on_battery_mac(batt: &str) -> Option<bool> {
    let first = batt.lines().next()?;
    if first.contains("'Battery Power'") {
        Some(true)
    } else if first.contains("'AC Power'") || first.contains("'UPS Power'") {
        Some(false)
    } else {
        None
    }
}

/// Whether `pmset -g`'s settings in use have Low Power Mode on: `lowpowermode 1` (macOS 12 to
/// 13), or `powermode 1` (later; 2 is High Power).
#[cfg(any(test, target_os = "macos"))]
pub(super) fn low_power_mode_mac(settings: &str) -> Option<bool> {
    settings.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let (name, value) = (words.next()?, words.next()?);
        matches!(name, "lowpowermode" | "powermode").then(|| value == "1")
    })
}

/// What a small file of the system's says, trimmed (none past [`SAID_MOST`]).
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn said(path: &Path) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(SAID_MOST).read_to_string(&mut text).ok()?;
    Some(text.trim().to_string())
}

/// Whether Linux's power supplies under `supplies` (`/sys/class/power_supply`) say the computer
/// runs from its battery: one discharging, and none plugged in (`None`: none says either way).
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
pub(super) fn on_battery_linux(supplies: &Path) -> Option<bool> {
    let (mut plugged, mut discharging) = (false, false);
    for supply in std::fs::read_dir(supplies).ok()?.flatten().take(32) {
        let dir = supply.path();
        match said(&dir.join("type")).as_deref() {
            Some("Mains" | "USB") => plugged |= said(&dir.join("online")).as_deref() == Some("1"),
            Some("Battery") => discharging |= said(&dir.join("status")).as_deref() == Some("Discharging"),
            _ => {}
        }
    }
    (plugged || discharging).then_some(discharging && !plugged)
}

/// Whether Linux's platform profile (`/sys/firmware/acpi/platform_profile`) is low power.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
pub(super) fn low_power_profile_linux(profile: &Path) -> bool {
    said(profile).is_some_and(|p| p == "low-power")
}

/// Whether the computer is on battery or in Low Power Mode now.
fn low_now() -> bool {
    #[cfg(target_os = "macos")]
    {
        let report = |args: &[&str]| {
            let out = std::process::Command::new("/usr/bin/pmset").args(args).stdin(std::process::Stdio::null()).output().ok()?;
            let bytes = out.stdout.get(..out.stdout.len().min(SAID_MOST as usize))?;
            Some(String::from_utf8_lossy(bytes).into_owned())
        };
        let battery = report(&["-g", "batt"]).and_then(|r| on_battery_mac(&r));
        let mode = report(&["-g"]).and_then(|r| low_power_mode_mac(&r));
        battery == Some(true) || mode == Some(true)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        on_battery_linux(Path::new("/sys/class/power_supply")) == Some(true)
            || low_power_profile_linux(Path::new("/sys/firmware/acpi/platform_profile"))
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Where the power comes from, followed on a thread of its own: whether it's low (on battery,
/// or in Low Power Mode), `changed` called as that changes. `None`: no thread could be started
/// (it then counts as plugged in).
pub(super) fn follow(changed: impl Fn() + Send + 'static) -> Option<Arc<AtomicBool>> {
    let low = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&low);
    let started = std::thread::Builder::new().name("power".into()).spawn(move || {
        loop {
            let now = low_now();
            if told.swap(now, Ordering::AcqRel) != now {
                changed();
            }
            std::thread::sleep(LOOK_EVERY);
        }
    });
    match started {
        Ok(_) => Some(low),
        Err(e) => {
            log::warn!("background work: where the power comes from can't be followed ({e})");
            None
        }
    }
}
