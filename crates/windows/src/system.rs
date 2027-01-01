//! What Windows tells us about music and Bluetooth. One background thread waits
//! for events, so nothing here polls while nothing happens.

use crate::clock::now;
use crate::discord;
use crate::notices::Heard;
use crate::update::Offer;
use island_core::canvas::Image;
use island_core::cover::Cover;
use island_core::state::{Media, Track};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Media::Control::*;
use windows::Media::MediaPlaybackType;
use windows::Storage::Streams::IRandomAccessStreamWithContentType;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{GUID, HSTRING, IInspectable, Interface, Result, init_mta};
use windows_collections::IIterable;

/// Carries a boxed `UiEvent` in its LPARAM.
pub const WM_UI_EVENT: u32 = WM_APP + 1;

/// Covers are kept at this size, enough for the island at 200% scaling.
const ART_SIDE: u32 = 112;
const BATTERY_CHECK: Duration = Duration::from_secs(600);
/// A device that drops and returns within this time is not news.
const QUIET: Duration = Duration::from_secs(60);
const LOW_BATTERY: u8 = 20;

pub enum UiEvent {
    Track(Option<Track>),
    Art(Option<Image>),
    /// What Discord says about its call.
    Discord(discord::News),
    /// Somebody's picture there.
    Face {
        link: String,
        image: Image,
    },
    /// The picture Explorer shows for a file.
    Thumb {
        path: String,
        image: Image,
    },
    /// What is behind the island, or nothing if it could not be copied.
    Glass(Option<Image>),
    /// The picture the person chose to fill the island with, once by name and then drawn.
    PictureChosen(String),
    /// A settings file of an assistant that the person pointed to.
    ProfileChosen(String),
    Picture(Image),
    DeviceConnected {
        name: String,
        battery: Option<u8>,
    },
    DeviceDisconnected {
        name: String,
    },
    DeviceLow {
        name: String,
        battery: u8,
    },
    /// The notifications there are.
    Heard {
        result: std::result::Result<Vec<Heard>, String>,
        asked: bool,
    },
    Update {
        result: std::result::Result<Option<Offer>, String>,
        asked: bool,
    },
    /// The new version is in place, or the reason it is not.
    Installed(std::result::Result<(), String>),
}

/// Hands events to the window's thread.
#[derive(Clone, Copy)]
pub struct Notify(isize);

impl Notify {
    pub fn new(hwnd: HWND) -> Self {
        Self(hwnd.0 as isize)
    }

    pub fn send(&self, event: UiEvent) {
        let event = Box::into_raw(Box::new(event));
        // SAFETY: the window takes ownership of the box when it gets the message,
        // and we take it back if the message could not be posted.
        unsafe {
            let hwnd = HWND(self.0 as *mut _);
            if PostMessageW(Some(hwnd), WM_UI_EVENT, WPARAM(0), LPARAM(event as isize)).is_err() {
                drop(Box::from_raw(event));
            }
        }
    }
}

pub enum Request {
    Previous,
    PlayPause,
    Next,
    SessionChanged,
    TrackChanged,
    PlaybackChanged,
    TimelineChanged,
    Appeared(Device),
    Vanished(HSTRING),
    /// The devices connected before we started have all been listed.
    Listed,
    Quit,
}

/// What to follow.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Wanted {
    pub music: bool,
    pub bluetooth: bool,
}

pub struct Device {
    id: HSTRING,
    name: String,
    container: Option<GUID>,
}

pub fn start(notify: Notify, wanted: Wanted) -> Sender<Request> {
    let (sender, receiver) = channel();
    let ours = sender.clone();
    std::thread::spawn(move || {
        let _ = init_mta();
        run(&notify, wanted, &ours, &receiver);
    });
    sender
}

fn run(notify: &Notify, wanted: Wanted, sender: &Sender<Request>, requests: &Receiver<Request>) {
    let mut music = wanted.music.then(|| Music::new(sender.clone()).ok()).flatten();
    if let Some(music) = &mut music {
        music.follow_current();
        music.report(notify, true);
    }
    let mut bluetooth = Bluetooth::new(sender, wanted.bluetooth);
    loop {
        // Battery levels have no event, so check now and then, but only with
        // something connected.
        let batteries = (!bluetooth.devices.is_empty()).then_some(BATTERY_CHECK);
        let cover = music.as_ref().and_then(|m| m.cover.next());
        let cover = cover.map(|at| Duration::from_millis(at.saturating_sub(now())));
        let request = match [batteries, cover].into_iter().flatten().min() {
            None => requests.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(wait) => requests.recv_timeout(wait),
        };
        match request {
            Err(RecvTimeoutError::Timeout) if cover.is_some() => {
                if let Some(music) = &mut music {
                    music.report(notify, false);
                }
            }
            Err(RecvTimeoutError::Disconnected) | Ok(Request::Quit) => return,
            Err(RecvTimeoutError::Timeout) => bluetooth.check_batteries(notify),
            Ok(Request::Appeared(device)) => bluetooth.appeared(device, notify),
            Ok(Request::Vanished(id)) => bluetooth.vanished(&id, notify),
            Ok(Request::Listed) => bluetooth.lists_pending -= 1,
            Ok(request) => {
                let Some(music) = &mut music else { continue };
                match request {
                    Request::SessionChanged => {
                        music.follow_current();
                        music.report(notify, true);
                    }
                    Request::TrackChanged => music.report(notify, true),
                    Request::PlaybackChanged | Request::TimelineChanged => music.report(notify, false),
                    command => music.control(&command),
                }
            }
        }
    }
}

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

struct Music {
    manager: Manager,
    /// Stops telling us about another current player.
    current: i64,
    sender: Sender<Request>,
    /// The session we listen to, with the tokens that stop listening.
    session: Option<(Session, [i64; 3])>,
    cover: Cover,
}

impl Music {
    fn new(sender: Sender<Request>) -> Result<Self> {
        let manager = Manager::RequestAsync()?.join()?;
        let changed = sender.clone();
        let current = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = changed.send(Request::SessionChanged);
            Ok(())
        }))?;
        Ok(Self {
            manager,
            current,
            sender,
            session: None,
            cover: Cover::default(),
        })
    }

    fn let_go(&mut self) {
        if let Some((old, [track, playback, timeline])) = self.session.take() {
            let _ = old.RemoveMediaPropertiesChanged(track);
            let _ = old.RemovePlaybackInfoChanged(playback);
            let _ = old.RemoveTimelinePropertiesChanged(timeline);
        }
    }

    /// Listens to whichever player Windows considers current.
    fn follow_current(&mut self) {
        self.let_go();
        let Ok(session) = self.manager.GetCurrentSession() else {
            return;
        };
        let (a, b, c) = (self.sender.clone(), self.sender.clone(), self.sender.clone());
        let track = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = a.send(Request::TrackChanged);
            Ok(())
        }));
        let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = b.send(Request::PlaybackChanged);
            Ok(())
        }));
        let timeline = session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = c.send(Request::TimelineChanged);
            Ok(())
        }));
        self.session = Some((
            session,
            [track, playback, timeline].map(Result::unwrap_or_default),
        ));
    }

    /// Tells what is playing. `news` means that something about the song has changed.
    fn report(&mut self, notify: &Notify, news: bool) {
        let session = self.session.as_ref().map(|s| &s.0);
        let Some((track, properties)) = session.and_then(|s| read_track(s).ok()) else {
            notify.send(UiEvent::Track(None));
            notify.send(UiEvent::Art(None));
            self.cover = Cover::default();
            return;
        };
        if self.cover.is_due(&track.title, &track.artist, news, now()) {
            let art = read_art(&properties).ok();
            if self.cover.found(art.as_ref().map(Image::number)) {
                notify.send(UiEvent::Art(art));
            }
        }
        notify.send(UiEvent::Track(Some(track)));
    }

    fn control(&self, request: &Request) {
        let Some((session, _)) = &self.session else {
            return;
        };
        // The player reports back through its events.
        let _ = match request {
            Request::Previous => session.TrySkipPreviousAsync(),
            Request::Next => session.TrySkipNextAsync(),
            _ => session.TryTogglePlayPauseAsync(),
        };
    }
}

impl Drop for Music {
    fn drop(&mut self) {
        self.let_go();
        let _ = self.manager.RemoveCurrentSessionChanged(self.current);
    }
}

fn read_track(
    session: &Session,
) -> Result<(Track, GlobalSystemMediaTransportControlsSessionMediaProperties)> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let playback = session.GetPlaybackInfo()?;
    let controls = playback.Controls()?;
    let (duration, position, as_of) = read_timeline(session).unwrap_or_default();
    let track = Track {
        media: read_media(session, &playback),
        title: properties.Title()?.to_string_lossy(),
        artist: properties.Artist()?.to_string_lossy(),
        playing: playback.PlaybackStatus()?
            == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing,
        can_previous: controls.IsPreviousEnabled()?,
        can_next: controls.IsNextEnabled()?,
        duration,
        position,
        as_of,
    };
    Ok((track, properties))
}

/// Browsers call everything they play music, so their word does not count.
fn read_media(session: &Session, playback: &GlobalSystemMediaTransportControlsSessionPlaybackInfo) -> Media {
    const BROWSERS: [&str; 7] = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc"];
    let app = session.SourceAppUserModelId().unwrap_or_default();
    let app = app.to_string_lossy().to_ascii_lowercase();
    let program = app.rsplit(['\\', '!']).next().unwrap_or_default();
    let kind = playback.PlaybackType().and_then(|t| t.Value());
    match kind {
        _ if BROWSERS.iter().any(|b| program.starts_with(b)) => Media::Other,
        Ok(MediaPlaybackType::Music) => Media::Song,
        Ok(MediaPlaybackType::Video) => Media::Video,
        _ => Media::Other,
    }
}

/// Length, position and when that position was right, all in milliseconds.
fn read_timeline(session: &Session) -> Result<(u64, u64, u64)> {
    /// From 1601, where Windows starts counting, to 1970.
    const EPOCH: i64 = 11_644_473_600_000;
    let t = session.GetTimelineProperties()?;
    let ms = |ticks: i64| (ticks / 10_000).max(0) as u64;
    let start = t.StartTime()?.duration;
    let as_of = t.LastUpdatedTime()?.universal_time / 10_000 - EPOCH;
    // Some players never fill this in. Then the position is as good as new.
    let as_of = if as_of > 0 { as_of as u64 } else { now() };
    Ok((
        ms(t.EndTime()?.duration - start),
        ms(t.Position()?.duration - start),
        as_of,
    ))
}

/// Decodes the cover straight to the small size we keep.
fn read_art(properties: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Result<Image> {
    decode(&properties.Thumbnail()?.OpenReadAsync()?.join()?, ART_SIDE)
}

/// Decodes a picture so that its shorter side has the given length.
pub fn decode(stream: &IRandomAccessStreamWithContentType, short_side: u32) -> Result<Image> {
    // SAFETY: COM calls on this thread's apartment.
    unsafe {
        let stream: IStream = CreateStreamOverRandomAccessStream(stream)?;
        let factory = imaging()?;
        let decoder =
            factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        first_frame(&factory, &decoder, short_side)
    }
}

/// The same for the content of a file.
pub fn decode_bytes(bytes: &[u8], short_side: u32) -> Result<Image> {
    // SAFETY: as above. The bytes outlive the stream that reads them.
    unsafe {
        let factory = imaging()?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let options = WICDecodeMetadataCacheOnDemand;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), options)?;
        first_frame(&factory, &decoder, short_side)
    }
}

fn imaging() -> Result<IWICImagingFactory> {
    // SAFETY: plain COM call.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn first_frame(factory: &IWICImagingFactory, decoder: &IWICBitmapDecoder, short_side: u32) -> Result<Image> {
    // SAFETY: COM calls on this thread's apartment, with buffers sized to match.
    unsafe {
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let short = w.min(h).max(1);
        let fit = |side: u32| {
            (side as u64 * short_side as u64 / short as u64).clamp(1, 4 * short_side as u64) as u32
        };
        let (w, h) = (fit(w), fit(h));
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut bytes = vec![0u8; (w * h * 4) as usize];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut bytes)?;
        let px = bytes
            .as_chunks()
            .0
            .iter()
            .map(|p| u32::from_le_bytes(*p))
            .collect();
        Ok(Image {
            w: w as usize,
            h: h as usize,
            px,
        })
    }
}

struct Bluetooth {
    devices: Vec<Device>,
    /// Low batteries already reported, by device name.
    warned: Vec<String>,
    last_seen: HashMap<String, Instant>,
    lists_pending: i32,
    /// Watching stops when these are dropped.
    _watchers: Vec<DeviceWatcher>,
}

const CONTAINER: &str = "System.Devices.Aep.ContainerId";
/// DEVPKEY_Bluetooth_Battery, the level shown in Windows' own settings.
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

fn property<T>(device: &DeviceInformation, name: &str) -> Option<T>
where
    T: windows::core::RuntimeType + 'static,
{
    let value = device.Properties().ok()?.Lookup(&HSTRING::from(name)).ok()?;
    value.cast::<IReference<T>>().ok()?.Value().ok()
}

fn watch(selector: &HSTRING, sender: &Sender<Request>) -> Result<DeviceWatcher> {
    let wanted = IIterable::<HSTRING>::from(vec![HSTRING::from(CONTAINER)]);
    let watcher = DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(selector, &wanted)?;
    let (added, removed, listed) = (sender.clone(), sender.clone(), sender.clone());
    watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
        move |_, device| {
            if let Some(device) = device.as_ref() {
                let _ = added.send(Request::Appeared(Device {
                    id: device.Id()?,
                    name: device.Name()?.to_string_lossy(),
                    container: property(device, CONTAINER),
                }));
            }
            Ok(())
        },
    ))?;
    watcher.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(
        move |_, device| {
            if let Some(device) = device.as_ref() {
                let _ = removed.send(Request::Vanished(device.Id()?));
            }
            Ok(())
        },
    ))?;
    watcher.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(
        move |_, _| {
            let _ = listed.send(Request::Listed);
            Ok(())
        },
    ))?;
    watcher.Start()?;
    Ok(watcher)
}

/// Reads the level Windows keeps for the device, if the device reports one.
fn battery(device: &Device) -> Option<u8> {
    let filter = HSTRING::from(format!(
        "System.Devices.ContainerId:=\"{{{:?}}}\"",
        device.container?
    ));
    let wanted = IIterable::<HSTRING>::from(vec![HSTRING::from(BATTERY)]);
    let kind = DeviceInformationKind::Device;
    let nodes =
        DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&filter, &wanted, kind);
    let nodes = nodes.ok()?.join().ok()?;
    nodes.into_iter().find_map(|node| property::<u8>(&node, BATTERY))
}

impl Bluetooth {
    fn new(sender: &Sender<Request>, wanted: bool) -> Self {
        let connected = BluetoothConnectionStatus::Connected;
        let selectors = [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(connected),
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(connected),
        ];
        let watchers: Vec<_> = selectors
            .into_iter()
            .filter(|_| wanted)
            .flatten()
            .filter_map(|s| watch(&s, sender).ok())
            .collect();
        Self {
            devices: Vec::new(),
            warned: Vec::new(),
            last_seen: HashMap::new(),
            lists_pending: watchers.len() as i32,
            _watchers: watchers,
        }
    }

    fn is_connected(&self, name: &str) -> bool {
        self.devices.iter().any(|d| d.name == name)
    }

    /// Whether to stay silent about a device because it was just here.
    fn recent(&mut self, name: &str) -> bool {
        let last = self.last_seen.insert(name.into(), Instant::now());
        last.is_some_and(|t| t.elapsed() < QUIET)
    }

    fn appeared(&mut self, device: Device, notify: &Notify) {
        // Many headphones show up twice, once for each kind of Bluetooth.
        let known = self.is_connected(&device.name);
        let name = device.name.clone();
        self.devices.push(device);
        if known || name.is_empty() || self.lists_pending > 0 || self.recent(&name) {
            return;
        }
        // The level arrives shortly after the connection.
        std::thread::sleep(Duration::from_secs(2));
        let battery = self.devices.last().and_then(battery);
        notify.send(UiEvent::DeviceConnected { name, battery });
    }

    fn vanished(&mut self, id: &HSTRING, notify: &Notify) {
        let Some(index) = self.devices.iter().position(|d| d.id == *id) else {
            return;
        };
        let name = self.devices.remove(index).name;
        if name.is_empty() || self.is_connected(&name) {
            return;
        }
        self.warned.retain(|w| *w != name);
        if !self.recent(&name) {
            notify.send(UiEvent::DeviceDisconnected { name });
        }
    }

    fn check_batteries(&mut self, notify: &Notify) {
        for device in &self.devices {
            let Some(level) = battery(device) else { continue };
            let warned = self.warned.contains(&device.name);
            if level > LOW_BATTERY {
                self.warned.retain(|w| *w != device.name);
            } else if !warned {
                self.warned.push(device.name.clone());
                notify.send(UiEvent::DeviceLow {
                    name: device.name.clone(),
                    battery: level,
                });
            }
        }
    }
}
