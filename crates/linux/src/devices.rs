//! The computer's own battery, from UPower, and Bluetooth devices, from BlueZ. Both
//! report changes over the system bus.

use crate::bus::{Bus, Kind, Message, Value};
use std::time::{Duration, Instant};

const POWER: &str = "org.freedesktop.UPower";
const POWER_PATH: &str = "/org/freedesktop/UPower";
const BATTERY_PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const BATTERY: &str = "org.freedesktop.UPower.Device";
const BLUEZ: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";
const DEVICE_BATTERY: &str = "org.bluez.Battery1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// A device that drops and returns within this time is not news.
const QUIET: Duration = Duration::from_secs(60);
/// Its battery is known a moment after it has connected.
const SETTLE: Duration = Duration::from_millis(1500);
const LOW_BATTERY: u8 = 20;

#[derive(Default)]
struct Device {
    path: String,
    name: String,
    connected: bool,
    battery: Option<u8>,
    /// Its low battery was reported already.
    warned: bool,
    /// Report that it connected at this time.
    due: Option<Instant>,
    left: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum News {
    /// Charge in percent and whether it is plugged in, or nothing without a battery.
    Power(Option<(u8, bool)>),
    Connected(String, Option<u8>),
    Disconnected(String),
    Low(String, u8),
}

#[derive(Default)]
pub struct Devices {
    asked_line: u32,
    asked_battery: u32,
    asked_devices: u32,
    /// Whether it runs on battery.
    on_battery: Option<bool>,
    /// The charge, once it is known. Nothing inside if there is no battery.
    charge: Option<Option<u8>>,
    all: Vec<Device>,
    /// The devices that were there from the start are no news.
    listed: bool,
}

impl Devices {
    pub fn start(bus: &mut Bus) -> Self {
        bus.listen(&format!(
            "type='signal',sender='{POWER}',interface='{PROPERTIES}',path_namespace='{POWER_PATH}'"
        ));
        bus.listen(&format!(
            "type='signal',sender='{BLUEZ}',interface='{PROPERTIES}'"
        ));
        bus.listen(&format!(
            "type='signal',sender='{BLUEZ}',interface='org.freedesktop.DBus.ObjectManager'"
        ));
        Self {
            asked_line: bus.properties(POWER, POWER_PATH, POWER),
            asked_battery: bus.properties(POWER, BATTERY_PATH, BATTERY),
            asked_devices: list_devices(bus),
            ..Default::default()
        }
    }

    fn power(&mut self, v: &Value) -> Vec<News> {
        if let Some(on) = v.get("OnBattery").and_then(Value::bool) {
            self.on_battery = Some(on);
        }
        if let Some(percent) = v.get("Percentage").and_then(Value::int) {
            // 2 stands for a battery. Without one, this is made up.
            let real = v.get("Type").and_then(Value::int).is_none_or(|t| t == 2)
                && v.get("IsPresent").and_then(Value::bool) != Some(false);
            let known_missing = self.charge == Some(None) && v.get("Type").is_none();
            self.charge = Some((real && !known_missing).then_some(percent.clamp(0, 100) as u8));
        }
        match (self.charge, self.on_battery) {
            (Some(charge), Some(on_battery)) => vec![News::Power(charge.map(|c| (c, !on_battery)))],
            _ => Vec::new(),
        }
    }

    fn device(&mut self, path: &str) -> &mut Device {
        let at = self.all.iter().position(|d| d.path == path).unwrap_or_else(|| {
            self.all.push(Device {
                path: path.into(),
                ..Default::default()
            });
            self.all.len() - 1
        });
        &mut self.all[at]
    }

    /// Takes the properties of one of a device's interfaces.
    fn update(&mut self, path: &str, interface: &str, v: &Value) -> Vec<News> {
        let mut news = Vec::new();
        let listed = self.listed;
        if interface == DEVICE {
            let device = self.device(path);
            if let Some(name) = v.get("Alias").or(v.get("Name")).and_then(Value::text) {
                device.name = name.into();
            }
            let connected = v.get("Connected").and_then(Value::bool);
            if let Some(connected) = connected.filter(|c| *c != device.connected) {
                device.connected = connected;
                let back = device.left.is_some_and(|l| l.elapsed() < QUIET);
                if connected {
                    device.due = (listed && !back).then(|| Instant::now() + SETTLE);
                } else {
                    let told = device.due.take().is_none();
                    device.left = Some(Instant::now());
                    (device.battery, device.warned) = (None, false);
                    if listed && told && !back {
                        news.push(News::Disconnected(device.name.clone()));
                    }
                }
            }
        }
        if interface == DEVICE_BATTERY
            && let Some(percent) = v.get("Percentage").and_then(Value::int)
        {
            let device = self.device(path);
            let percent = percent.clamp(0, 100) as u8;
            device.battery = Some(percent);
            if percent > LOW_BATTERY + 5 {
                device.warned = false;
            } else if percent <= LOW_BATTERY && !device.warned && device.connected {
                device.warned = true;
                news.push(News::Low(device.name.clone(), percent));
            }
        }
        news
    }

    pub fn take(&mut self, bus: &mut Bus, m: &Message) -> Vec<News> {
        if m.kind != Kind::Signal {
            let Some(v) = m.arg(0).filter(|_| m.kind == Kind::Answer) else {
                // Without UPower or Bluetooth there is nothing to tell.
                self.listed |= m.answers == self.asked_devices;
                return Vec::new();
            };
            if m.answers == self.asked_line || m.answers == self.asked_battery {
                return self.power(v);
            }
            if m.answers == self.asked_devices {
                let mut news = Vec::new();
                for (path, interfaces) in v.entries() {
                    for (interface, properties) in interfaces.entries() {
                        let names = path.text().zip(interface.text());
                        let (path, interface) = names.unwrap_or_default();
                        news.extend(self.update(path, interface, properties));
                    }
                }
                self.listed = true;
                return news;
            }
            return Vec::new();
        }
        match m.member.as_str() {
            "PropertiesChanged" => {
                let Some(v) = m.arg(1) else { return Vec::new() };
                if m.text(0) == POWER || m.path == BATTERY_PATH {
                    return self.power(v);
                }
                let known = self.all.iter().any(|d| d.path == m.path && !d.name.is_empty());
                if m.text(0) == DEVICE && !known {
                    // Its name is not part of the news.
                    self.asked_devices = list_devices(bus);
                }
                self.update(&m.path, m.text(0), v)
            }
            "InterfacesAdded" => {
                let path = m.text(0).to_string();
                let all = m.arg(1).map(Value::entries).unwrap_or_default();
                all.iter()
                    .flat_map(|(name, v)| self.update(&path, name.text().unwrap_or_default(), v))
                    .collect()
            }
            "InterfacesRemoved" => {
                let gone = m.arg(1).map(Value::list).unwrap_or_default();
                if gone.iter().any(|i| i.text() == Some(DEVICE)) {
                    self.all.retain(|d| d.path != m.path && d.path != m.text(0));
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// When `connected` has something to say.
    pub fn due(&self) -> Option<Instant> {
        self.all.iter().filter_map(|d| d.due).min()
    }

    /// The devices whose connection can be told now.
    pub fn connected(&mut self) -> Vec<News> {
        let now = Instant::now();
        let due = self.all.iter_mut().filter(|d| d.due.is_some_and(|t| t <= now));
        due.map(|d| {
            d.due = None;
            News::Connected(d.name.clone(), d.battery)
        })
        .collect()
    }
}

fn list_devices(bus: &mut Bus) -> u32 {
    let interface = "org.freedesktop.DBus.ObjectManager";
    bus.call(BLUEZ, "/", interface, "GetManagedObjects", "", &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(all: &[(&str, Value)]) -> Value {
        let entry = |(k, v): &(&str, Value)| (Value::str(k), Value::variant("v", v.clone()));
        Value::Dict(all.iter().map(entry).collect())
    }

    #[test]
    fn a_battery_counts_only_if_it_is_real() {
        let mut d = Devices::default();
        assert_eq!(d.power(&dict(&[("OnBattery", Value::Bool(true))])), []);
        let battery = [("Percentage", Value::Double(63.4)), ("Type", Value::Int(2))];
        assert_eq!(d.power(&dict(&battery)), [News::Power(Some((63, false)))]);
        assert_eq!(
            d.power(&dict(&[("OnBattery", Value::Bool(false))])),
            [News::Power(Some((63, true)))]
        );
        let none = [("Percentage", Value::Double(0.0)), ("Type", Value::Int(0))];
        assert_eq!(d.power(&dict(&none)), [News::Power(None)]);
    }

    #[test]
    fn devices_are_news_only_after_the_start() {
        let mut d = Devices::default();
        let on = |c| dict(&[("Alias", Value::str("Buds")), ("Connected", Value::Bool(c))]);
        assert_eq!(d.update("/a", DEVICE, &on(true)), []);
        assert_eq!(d.due(), None);
        d.listed = true;
        assert_eq!(
            d.update("/a", DEVICE, &on(false)),
            [News::Disconnected("Buds".into())]
        );
        // Back within a moment.
        assert_eq!(d.update("/a", DEVICE, &on(true)), []);
        assert_eq!(d.due(), None);
        assert_eq!(d.update("/b", DEVICE, &on(true)), []);
        assert!(d.due().is_some() && d.connected().is_empty());
        let level = |p| dict(&[("Percentage", Value::Byte(p))]);
        assert_eq!(d.update("/b", DEVICE_BATTERY, &level(40)), []);
        assert_eq!(
            d.update("/b", DEVICE_BATTERY, &level(20)),
            [News::Low("Buds".into(), 20)]
        );
        assert_eq!(d.update("/b", DEVICE_BATTERY, &level(19)), []);
    }
}
