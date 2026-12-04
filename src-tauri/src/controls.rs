//! Quick controls: Wi-Fi and Bluetooth, the audio output, the master
//! volume and each app's volume. The tab reads them while it is open; the
//! commands run off the main thread, as the system calls behind them can
//! take a moment.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};
use tauri::http::{Response, StatusCode, header};

use crate::icon_cache::IconCache;
use crate::peeks::DeviceForm;
use crate::{platform, protocol};

pub const APP_ICON_SCHEME: &str = "quiera-app";
const ICON_SIZE: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RadioKind {
    Wifi,
    Bluetooth,
}

/// Windows' power mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerMode {
    Efficiency,
    Balanced,
    Performance,
}

/// One physical monitor's brightness (DDC/CI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayBrightness {
    pub id: usize,
    pub name: String,
    pub level: u8,
}

/// Mirrors `Screen` in `src/ipc/controls.ts`: read when the tab opens,
/// apart from the audio, as DDC/CI can take a moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Screen {
    /// None when no monitor lets software change it.
    pub brightness: Option<u8>,
    pub displays: Vec<DisplayBrightness>,
    pub warmth: u8,
    pub power: Option<PowerMode>,
}

/// What the platform reads.
pub struct RawControls {
    pub radios: Vec<(RadioKind, bool)>,
    pub outputs: Vec<RawOutput>,
    /// Level 0–100 and mute, when there is an output.
    pub master: Option<(u8, bool)>,
    pub apps: Vec<RawApp>,
}

pub struct RawOutput {
    pub id: String,
    pub short: String,
    pub full: String,
    pub desc: String,
    pub form: DeviceForm,
    pub default: bool,
}

pub struct RawApp {
    pub path: PathBuf,
    pub name: String,
    pub level: u8,
    pub muted: bool,
}

/// Mirrors `Controls` in `src/ipc/controls.ts`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Controls {
    pub radios: Vec<Radio>,
    pub outputs: Vec<Output>,
    pub volume: Option<Level>,
    pub apps: Vec<App>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Radio {
    pub kind: RadioKind,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    pub id: String,
    pub name: String,
    pub form: DeviceForm,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Level {
    pub level: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// Stable for the app (from its path): what the commands take.
    pub key: String,
    pub name: String,
    pub icon: String,
    pub level: u8,
    pub muted: bool,
}

/// App paths by key, so commands never take a path from the page.
static APPS: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Mutex::default);
/// App icons (PNG) by key.
static ICONS: LazyLock<IconCache> = LazyLock::new(IconCache::default);

fn key_of(path: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// "Voicemeeter Input (VB-Audio Voicemeeter VAIO)": the endpoint's own
/// description with its device, or the full name without one.
fn described(o: &RawOutput) -> String {
    match o.desc.as_str() {
        "" => o.full.clone(),
        desc => format!("{desc} ({})", o.short),
    }
}

/// Output names: the device's short name, unless another output shares it
/// (the speakers and headphones of one sound card): then the full name,
/// then the description with the device (virtual cables), then a number.
pub fn output_names(outputs: &[RawOutput]) -> Vec<String> {
    let short = |o: &RawOutput| o.short.clone();
    let full = |o: &RawOutput| o.full.clone();
    let levels: [&dyn Fn(&RawOutput) -> String; 3] = [&short, &full, &described];
    let mut names: Vec<String> = outputs
        .iter()
        .map(|o| {
            levels
                .iter()
                .map(|name| (name(o), name))
                .find(|(n, name)| outputs.iter().filter(|x| name(x) == *n).count() == 1)
                .map_or_else(|| described(o), |(n, _)| n)
        })
        .collect();
    // Still twins: number them.
    let original = names.clone();
    for (i, name) in names.iter_mut().enumerate() {
        if original.iter().filter(|n| *n == name).count() > 1 {
            let nth = original[..i].iter().filter(|n| *n == name).count() + 1;
            *name = format!("{name} {nth}");
        }
    }
    names
}

fn build(raw: RawControls) -> Controls {
    let names = output_names(&raw.outputs);
    let mut outputs: Vec<Output> = raw
        .outputs
        .into_iter()
        .zip(names)
        .map(|(o, name)| Output {
            id: o.id,
            name,
            form: o.form,
            default: o.default,
        })
        .collect();
    // The one in use first: it is the one people look for.
    outputs.sort_by_key(|o| !o.default);
    let mut radios = raw.radios;
    radios.sort_by_key(|(kind, _)| *kind != RadioKind::Wifi);
    let mut known = APPS.lock().unwrap_or_else(|e| e.into_inner());
    let apps = raw
        .apps
        .into_iter()
        .map(|a| {
            let key = key_of(&a.path);
            known.insert(key.clone(), a.path);
            App {
                icon: protocol::url(APP_ICON_SCHEME, &key),
                key,
                name: a.name,
                level: a.level,
                muted: a.muted,
            }
        })
        .collect();
    Controls {
        radios: radios
            .into_iter()
            .map(|(kind, on)| Radio { kind, on })
            .collect(),
        outputs,
        volume: raw.master.map(|(level, muted)| Level { level, muted }),
        apps,
    }
}

/// An icon URL for a window (its own icon, else its program's), and its
/// program's key, which its windows share.
pub fn app_icon_url(path: &Path, window: isize) -> (String, String) {
    let key = key_of(path);
    APPS.lock().unwrap_or_else(|e| e.into_inner()).entry(key.clone()).or_insert_with(|| path.to_path_buf());
    (protocol::url(APP_ICON_SCHEME, &format!("{key}~{window}")), key)
}

fn app_path(key: &str) -> Result<PathBuf, String> {
    APPS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .cloned()
        .ok_or_else(|| "unknown app".into())
}

#[tauri::command]
pub async fn controls_state() -> Controls {
    build(platform::read_controls())
}

#[tauri::command]
pub async fn controls_set_radio(kind: RadioKind, on: bool) -> Result<(), String> {
    platform::set_radio(kind, on)
}

#[tauri::command]
pub async fn controls_set_output(id: String) -> Result<(), String> {
    platform::set_default_output(&id)
}

#[tauri::command]
pub async fn controls_set_volume(level: u8) -> Result<(), String> {
    platform::set_master_volume(level)
}

#[tauri::command]
pub async fn controls_set_mute(muted: bool) -> Result<(), String> {
    platform::set_master_mute(muted)
}

#[tauri::command]
pub async fn controls_set_app_volume(key: String, level: u8) -> Result<(), String> {
    platform::set_app_volume(&app_path(&key)?, level)
}

#[tauri::command]
pub async fn controls_set_app_mute(key: String, muted: bool) -> Result<(), String> {
    platform::set_app_mute(&app_path(&key)?, muted)
}

#[tauri::command]
pub async fn controls_screen() -> Screen {
    let displays = platform::displays_brightness();
    let brightness = displays.first().map(|d| d.level);
    Screen {
        brightness,
        displays,
        warmth: platform::warmth(),
        power: platform::power_mode(),
    }
}

#[tauri::command]
pub async fn controls_set_brightness(level: u8) -> Result<(), String> {
    platform::set_brightness(level)
}

#[tauri::command]
pub async fn controls_set_display_brightness(id: usize, level: u8) -> Result<(), String> {
    platform::set_display_brightness(id, level)
}

#[tauri::command]
pub async fn controls_set_warmth(level: u8) -> Result<(), String> {
    platform::set_warmth(level)
}

#[tauri::command]
pub async fn controls_set_power(mode: PowerMode) -> Result<(), String> {
    platform::set_power_mode(mode)
}

/// Live Ethernet adapter status for the Controls panel.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EthernetInfo {
    pub name: String,
    pub up: bool,
    pub ip: Option<String>,
    pub speed_mbps: Option<u64>,
}

/// A nearby Wi-Fi network discovered by Windows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u8,
    pub connected: bool,
    pub secured: bool,
}

/// Mirrors `NetworkPanel` in `src/ipc/controls.ts`.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkPanel {
    pub ethernet: Option<EthernetInfo>,
    pub wifi_ssid: Option<String>,
    pub wifi_signal: Option<u8>,
    pub wifi_ip: Option<String>,
    pub wifi_networks: Vec<WifiNetwork>,
}

/// A paired or connected Bluetooth device for the Controls panel.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

#[cfg(windows)]
fn run_netsh(args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("netsh")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(windows)]
fn read_adapters() -> (Option<EthernetInfo>, Option<String>) {
    use std::net::Ipv4Addr;
    use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    const IF_TYPE_ETHERNET: u32 = 6;
    const IF_TYPE_WIFI: u32 = 71;
    const VIRTUAL: [&str; 9] = [
        "virtual", "hyper-v", "vmware", "virtualbox", "vpn", "tap-", "wireguard", "tailscale", "zerotier",
    ];
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut buffer: Vec<u64>;
    loop {
        buffer = vec![0; (size as usize).div_ceil(8)];
        let r = unsafe { GetAdaptersAddresses(u32::from(AF_INET.0), flags, None, Some(buffer.as_mut_ptr().cast()), &mut size) };
        if r == ERROR_BUFFER_OVERFLOW.0 {
            continue;
        }
        if r != 0 {
            return (None, None);
        }
        break;
    }
    let mut eth: Option<EthernetInfo> = None;
    let mut wifi_ip: Option<String> = None;
    let mut ptr = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    unsafe {
        while let Some(a) = ptr.as_ref() {
            ptr = a.Next;
            let desc = a.Description.to_string().unwrap_or_default();
            let low = desc.to_lowercase();
            if VIRTUAL.iter().any(|v| low.contains(v)) {
                continue;
            }
            let up = a.OperStatus == IfOperStatusUp;
            let mut ip = None;
            let mut u = a.FirstUnicastAddress;
            while let Some(uni) = u.as_ref() {
                u = uni.Next;
                let sa = uni.Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET {
                    let sin = &*sa.cast::<SOCKADDR_IN>();
                    let addr = Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    if !addr.is_link_local() && !addr.is_loopback() {
                        ip = Some(addr.to_string());
                        break;
                    }
                }
            }
            if a.IfType == IF_TYPE_ETHERNET {
                let speed = (a.TransmitLinkSpeed > 0 && a.TransmitLinkSpeed < u64::MAX)
                    .then_some(a.TransmitLinkSpeed / 1_000_000)
                    .filter(|&s| s > 0);
                let name = a.FriendlyName.to_string().unwrap_or_else(|_| "Ethernet".into());
                if up || eth.is_none() {
                    eth = Some(EthernetInfo { name, up, ip, speed_mbps: speed });
                }
            } else if a.IfType == IF_TYPE_WIFI && up && wifi_ip.is_none() {
                wifi_ip = ip;
            }
        }
    }
    (eth, wifi_ip)
}

#[cfg(windows)]
fn parse_wifi_interface(text: &str) -> (Option<String>, Option<u8>) {
    let mut ssid = None;
    let mut signal = None;
    let mut connected = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if key == "state" {
            connected = val.eq_ignore_ascii_case("connected");
        } else if key == "ssid" && !val.is_empty() {
            ssid = Some(val.to_owned());
        } else if key == "signal" {
            signal = val.trim_end_matches('%').trim().parse::<u8>().ok();
        }
    }
    if connected { (ssid, signal) } else { (None, None) }
}

#[cfg(windows)]
fn parse_wifi_networks(text: &str, current: Option<&str>) -> Vec<WifiNetwork> {
    let mut by_ssid: HashMap<String, WifiNetwork> = HashMap::new();
    let mut ssid = String::new();
    let mut secured = true;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if key.starts_with("ssid ") {
            ssid = val.to_owned();
            secured = true;
        } else if key == "authentication" {
            secured = !val.eq_ignore_ascii_case("open");
        } else if key == "signal" && !ssid.is_empty() {
            let sig = val.trim_end_matches('%').trim().parse::<u8>().unwrap_or(0);
            let connected = current.is_some_and(|c| c == ssid);
            by_ssid
                .entry(ssid.clone())
                .and_modify(|e| {
                    e.signal = e.signal.max(sig);
                    e.secured |= secured;
                })
                .or_insert(WifiNetwork { ssid: ssid.clone(), signal: sig, connected, secured });
        }
    }
    let mut list: Vec<WifiNetwork> = by_ssid.into_values().collect();
    list.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)).then(a.ssid.cmp(&b.ssid)));
    list.truncate(12);
    list
}

#[tauri::command]
pub async fn controls_network() -> NetworkPanel {
    #[cfg(windows)]
    {
        let (ethernet, wifi_ip) = read_adapters();
        let (wifi_ssid, wifi_signal) = run_netsh(&["wlan", "show", "interfaces"])
            .map(|t| parse_wifi_interface(&t))
            .unwrap_or((None, None));
        let wifi_networks = run_netsh(&["wlan", "show", "networks", "mode=bssid"])
            .map(|t| parse_wifi_networks(&t, wifi_ssid.as_deref()))
            .unwrap_or_default();
        NetworkPanel { ethernet, wifi_ssid, wifi_signal, wifi_ip, wifi_networks }
    }
    #[cfg(not(windows))]
    {
        NetworkPanel::default()
    }
}

#[tauri::command]
pub async fn controls_wifi_connect(ssid: String) -> Result<(), String> {
    let ssid = ssid.trim();
    if ssid.is_empty() || ssid.contains('"') || ssid.chars().any(char::is_control) {
        return Err("invalid network name".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("netsh")
            .args(["wlan", "connect", &format!("name={ssid}")])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(());
        }
        // Not a saved profile yet: open Windows Wi-Fi settings to enter password.
        let _ = std::process::Command::new("explorer.exe").arg("ms-settings:network-wifi").spawn();
        Ok(())
    }
    #[cfg(not(windows))]
    Ok(())
}

#[tauri::command]
pub async fn controls_bluetooth_devices() -> Vec<BtDevice> {
    #[cfg(windows)]
    {
        use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
        use windows::Foundation::IReference;
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        use windows::core::{HSTRING, Interface};
        use windows_collections::IIterable;
        const BLUETOOTH_CLASS: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
        const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
        const CONNECTED: &str = "{83DA6326-97A6-4088-9453-A1923F573B29} 15";
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let filter = HSTRING::from(format!("System.Devices.ClassGuid:=\"{BLUETOOTH_CLASS}\""));
        let props: IIterable<HSTRING> = vec![HSTRING::from(BATTERY), HSTRING::from(CONNECTED)].into();
        let Ok(op) = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &filter,
            &props,
            DeviceInformationKind::Device,
        ) else {
            return Vec::new();
        };
        let Ok(list) = op.join() else { return Vec::new() };
        let mut by_name: HashMap<String, BtDevice> = HashMap::new();
        for d in list {
            let Ok(name) = d.Name() else { continue };
            let name = name.to_string();
            if name.trim().is_empty() {
                continue;
            }
            let Ok(map) = d.Properties() else { continue };
            let connected = map
                .Lookup(&HSTRING::from(CONNECTED))
                .ok()
                .and_then(|v| v.cast::<IReference<bool>>().ok())
                .and_then(|r| r.Value().ok())
                .unwrap_or(false);
            let battery = map
                .Lookup(&HSTRING::from(BATTERY))
                .ok()
                .and_then(|v| v.cast::<IReference<u8>>().ok())
                .and_then(|r| r.Value().ok())
                .filter(|&b| b <= 100);
            by_name
                .entry(name.clone())
                .and_modify(|e| {
                    e.connected |= connected;
                    if e.battery.is_none() {
                        e.battery = battery;
                    }
                })
                .or_insert(BtDevice { name, connected, battery });
        }
        let mut out: Vec<BtDevice> = by_name.into_values().collect();
        out.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.cmp(&b.name)));
        out.truncate(12);
        out
    }
    #[cfg(not(windows))]
    Vec::new()
}

#[tauri::command]
pub fn controls_open_settings(page: String) {
    let uri = match page.as_str() {
        "wifi" => "ms-settings:network-wifi",
        "ethernet" => "ms-settings:network-ethernet",
        "bluetooth" => "ms-settings:bluetooth",
        "sound" => "ms-settings:sound",
        _ => return,
    };
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer.exe").arg(uri).spawn();
    #[cfg(not(windows))]
    let _ = uri;
}

/// Gives the screen its normal colours back (on quit).
pub fn reset_warmth() {
    if platform::warmth() != 0 {
        let _ = platform::set_warmth(0);
    }
}

/// Serves an app's icon (`/<key>`), read from the shell once per app.
pub fn serve_icon(path: &str, responder: tauri::UriSchemeResponder) {
    // `/<key>`, or `/<key>~<window>`: a program's icon, read from one of
    // its windows when it has one; cached once per program.
    let path = path.trim_start_matches('/');
    // `…@hd`: the Dock's large icon, from the program's file first (sharp
    // at any size), its window's small icon only when that fails.
    let (path, sized) = match crate::launcher::icon_size_suffix(path) {
        Some((p, size)) => (p, Some(size)),
        None => (path, None),
    };
    let (key, window) = match path.split_once('~') {
        Some((k, w)) => (k.to_owned(), Some(w.to_owned())),
        None => (path.to_owned(), None),
    };
    let cache = match sized {
        Some(size) => format!("{key}@s{size}"),
        None => key.clone(),
    };
    std::thread::spawn(move || {
        let icon_px = sized.unwrap_or(ICON_SIZE).max(128);
        let from_window = |w: Option<String>| w.and_then(|id| id.parse::<isize>().ok()).and_then(|id| platform::window_icon_png(id, icon_px));
        let png = ICONS.get_or_load(&cache, || {
            if let Some(size) = sized {
                platform::file_thumbnail(&app_path(&key).ok()?, size.max(128)).or_else(|| from_window(window))
            } else {
                from_window(window).or_else(|| platform::file_thumbnail(&app_path(&key).ok()?, ICON_SIZE))
            }
        });
        let response = match png {
            Some(png) => Response::builder()
                .header(header::CONTENT_TYPE, "image/png")
                .header(header::CACHE_CONTROL, "max-age=3600")
                .body(png),
            None => Response::builder()
                .status(StatusCode::NOT_FOUND)
                // Not cached by the web view: the icon may come later.
                .header(header::CACHE_CONTROL, "no-store")
                .body(Vec::new()),
        };
        responder.respond(response.unwrap_or_else(|_| Response::new(Vec::new())));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(short: &str, full: &str) -> RawOutput {
        with_desc(short, full, "")
    }

    fn with_desc(short: &str, full: &str, desc: &str) -> RawOutput {
        RawOutput {
            id: full.into(),
            short: short.into(),
            full: full.into(),
            desc: desc.into(),
            form: DeviceForm::Other,
            default: false,
        }
    }

    #[test]
    fn short_names_unless_two_outputs_share_one() {
        let outputs = [
            output("Realtek(R) Audio", "Haut-parleurs (Realtek(R) Audio)"),
            output("Realtek(R) Audio", "Casque (Realtek(R) Audio)"),
            output("WH-1000XM4", "Casque (WH-1000XM4 Stereo)"),
        ];
        assert_eq!(
            output_names(&outputs),
            [
                "Haut-parleurs (Realtek(R) Audio)",
                "Casque (Realtek(R) Audio)",
                "WH-1000XM4"
            ]
        );
    }

    #[test]
    fn virtual_cables_with_one_name_get_their_description_or_a_number() {
        let vm = "Haut-parleurs (VB-Audio Voicemeeter VAIO)";
        let device = "VB-Audio Voicemeeter VAIO";
        let outputs = [
            with_desc(device, vm, "Voicemeeter Input"),
            with_desc(device, vm, "Voicemeeter AUX Input"),
            with_desc(device, vm, ""),
            with_desc(device, vm, ""),
            output("WH-CH520", "Casque (WH-CH520)"),
        ];
        assert_eq!(
            output_names(&outputs),
            [
                format!("Voicemeeter Input ({device})"),
                format!("Voicemeeter AUX Input ({device})"),
                format!("{vm} 1"),
                format!("{vm} 2"),
                "WH-CH520".into(),
            ]
        );
    }

    #[test]
    fn apps_get_a_stable_key_and_commands_resolve_it() {
        let mut speakers = output("Realtek(R) Audio", "Haut-parleurs (Realtek(R) Audio)");
        let mut headphones = output("WH-CH520", "Casque (WH-CH520)");
        speakers.default = false;
        headphones.default = true;
        let controls = build(RawControls {
            radios: vec![(RadioKind::Bluetooth, true), (RadioKind::Wifi, true)],
            outputs: vec![speakers, headphones],
            master: Some((40, false)),
            apps: vec![RawApp {
                path: PathBuf::from(r"C:\Apps\Spotify.exe"),
                name: "Spotify".into(),
                level: 80,
                muted: false,
            }],
        });
        let key = &controls.apps[0].key;
        assert_eq!(key, &key_of(Path::new(r"C:\Apps\Spotify.exe")));
        assert_eq!(
            app_path(key).unwrap(),
            PathBuf::from(r"C:\Apps\Spotify.exe")
        );
        assert!(app_path("nope").is_err());
        assert_eq!(
            controls.volume,
            Some(Level {
                level: 40,
                muted: false
            })
        );
        assert_eq!(
            controls.outputs[0].name, "WH-CH520",
            "the output in use first"
        );
        assert_eq!(controls.radios[0].kind, RadioKind::Wifi, "Wi-Fi first");
    }
}
