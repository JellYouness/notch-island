//! The charge of a Bluetooth device. Only the system's own report tells it without
//! asking the person for anything, so a separate process reads that.

use crate::event::{UiEvent, send};
use serde_json::Value;
use std::process::{Command, Stdio};

/// The lowest charge the report gives for a device: headphones have one for each side.
fn charge(report: &Value, name: &str) -> Option<u8> {
    let connected = report["SPBluetoothDataType"][0]["device_connected"].as_array()?;
    let about = connected.iter().find_map(|d| d.get(name))?.as_object()?;
    let level = |(key, value): (&String, &Value)| {
        // The case may be empty while the headphones are full.
        let counts = key.starts_with("device_batteryLevel") && !key.ends_with("Case");
        let percent = value.as_str()?.trim_end_matches('%').trim().parse().ok()?;
        counts.then_some(percent)
    };
    about.iter().filter_map(level).min()
}

/// Looks up the charge of a device that has just connected.
pub fn look(name: String) {
    std::thread::spawn(move || {
        let report = Command::new("/usr/sbin/system_profiler")
            .args(["-json", "SPBluetoothDataType"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let report = report.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok());
        let battery = report.and_then(|r: Value| charge(&r, &name));
        send(UiEvent::Battery { name, battery });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_weaker_side() {
        let report = serde_json::json!({"SPBluetoothDataType": [{"device_connected": [
            {"Keyboard": {"device_batteryLevelMain": "90%"}},
            {"Pods": {"device_batteryLevelCase": "4%", "device_batteryLevelLeft": "61%",
                "device_batteryLevelRight": "58%", "device_minorType": "Headphones"}},
        ]}]});
        assert_eq!(charge(&report, "Pods"), Some(58));
        assert_eq!(charge(&report, "Keyboard"), Some(90));
        assert_eq!(charge(&report, "Mouse"), None);
    }
}
