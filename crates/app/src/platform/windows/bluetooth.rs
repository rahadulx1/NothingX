//! Finds connected, paired earbuds, opens an RFCOMM channel to their control
//! service and relays raw bytes. It knows nothing about the protocol.
//!
//! One background thread scans, connects and reads; writes happen on the
//! caller's thread. Winsock looks the channel up from the service id itself.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nothing_kit::Capabilities;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Devices::Bluetooth::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::Networking::WinSock::*;
use windows::Win32::System::Com::*;

use crate::link::{Events, Link, LinkEvent, Paired};
use crate::log;

const SERVICE: GUID = GUID::from_u128(0xaeac4a03_dff5_498f_843a_34487cf133eb);
const SCAN_INTERVAL: Duration = Duration::from_secs(3);
/// Audio devices with an unfamiliar name get this many tries before being
/// left alone until they reconnect (they're probably not Nothing earbuds).
const UNFAMILIAR_TRIES: u32 = 4;
const AUDIO_DEVICE_CLASS: u32 = 0x04;

struct Device {
    name: String,
    address: u64,
    connected: bool,
    is_audio: bool,
}

impl Device {
    fn looks_like_earbuds(&self) -> bool {
        Capabilities::looks_like_earbuds(&self.name)
    }
}

fn format_address(address: u64) -> String {
    let bytes = address.to_be_bytes();
    bytes[2..].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

fn paired_devices() -> Vec<Device> {
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: true.into(),
        fReturnRemembered: true.into(),
        fReturnConnected: true.into(),
        ..Default::default()
    };
    let mut info = BLUETOOTH_DEVICE_INFO { dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
    let mut devices = Vec::new();
    // SAFETY: both structs are initialized with their sizes and outlive the calls;
    // the search handle is closed once.
    unsafe {
        // Fails when there is no Bluetooth radio, it is off, or nothing is paired.
        let Ok(search) = BluetoothFindFirstDevice(&params, &mut info) else { return devices };
        loop {
            let end = info.szName.iter().position(|c| *c == 0).unwrap_or(info.szName.len());
            devices.push(Device {
                name: String::from_utf16_lossy(&info.szName[..end]),
                address: info.Address.Anonymous.ullLong,
                connected: info.fConnected.as_bool(),
                is_audio: (info.ulClassofDevice >> 8) & 0x1F == AUDIO_DEVICE_CLASS,
            });
            if BluetoothFindNextDevice(search, &mut info).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(search);
    }
    devices
}

/// The open channel, shared so writes and shutdown can reach it.
type SharedSocket = Arc<Mutex<Option<SOCKET>>>;

pub struct BluetoothLink {
    socket: SharedSocket,
    /// Wakes the scanner early; dropping it stops the thread.
    wake: Option<Sender<()>>,
    finished: Receiver<()>,
}

pub fn start_link(events: Events) -> Result<Box<dyn Link>, Box<dyn std::error::Error>> {
    // SAFETY: WSADATA is a plain output struct.
    let status = unsafe { WSAStartup(0x0202, &mut WSADATA::default()) };
    if status != 0 {
        return Err(format!("Windows networking is unavailable (error {status}).").into());
    }
    let socket = SharedSocket::default();
    let (wake, woken) = channel();
    let (done, finished) = channel();
    let shared = socket.clone();
    std::thread::spawn(move || {
        scan(&events, &shared, &woken);
        let _ = done.send(());
    });
    Ok(Box::new(BluetoothLink { socket, wake: Some(wake), finished }))
}

fn scan(events: &Events, shared: &SharedSocket, woken: &Receiver<()>) {
    let mut failures: HashMap<u64, u32> = HashMap::new();
    let mut announced = None;
    loop {
        let connected: Vec<Device> = paired_devices().into_iter().filter(|d| d.connected).collect();
        failures.retain(|address, _| connected.iter().any(|d| d.address == *address));

        // Keep "Connecting…" up between retries; clear it once no candidate is around.
        let familiar = connected.iter().find(|d| d.looks_like_earbuds()).map(|d| d.name.clone());
        if familiar != announced {
            announced = familiar.clone();
            events(LinkEvent::Connecting(familiar));
        }

        for device in connected {
            let tries = failures.entry(device.address).or_default();
            if !device.looks_like_earbuds() && (!device.is_audio || *tries >= UNFAMILIAR_TRIES) {
                continue;
            }
            match open_channel(device.address) {
                Ok(socket) => {
                    *tries = 0;
                    *shared.lock().unwrap() = Some(socket);
                    // `stop` may have run while the channel was opening.
                    if !matches!(woken.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)) {
                        events(LinkEvent::Connected { name: device.name, address: format_address(device.address) });
                        read_until_closed(socket, events);
                        events(LinkEvent::Disconnected);
                        announced = None;
                    }
                    shared.lock().unwrap().take();
                    // SAFETY: the socket was removed above, so nothing else uses it.
                    unsafe { closesocket(socket) };
                    break;
                }
                Err(error) => {
                    *tries += 1;
                    log(&format!("could not open {} (error {error}), attempt {tries}", device.name));
                }
            }
        }
        match woken.recv_timeout(SCAN_INTERVAL) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn open_channel(address: u64) -> Result<SOCKET, i32> {
    let target = SOCKADDR_BTH { addressFamily: AF_BTH, btAddr: address, serviceClassId: SERVICE, port: 0 };
    // SAFETY: `target` is a valid SOCKADDR_BTH and its exact size is passed.
    unsafe {
        let socket = socket(AF_BTH.into(), SOCK_STREAM, BTHPROTO_RFCOMM as i32).map_err(|_| WSAGetLastError().0)?;
        if connect(socket, (&raw const target).cast(), size_of::<SOCKADDR_BTH>() as i32) == 0 {
            return Ok(socket);
        }
        let error = WSAGetLastError().0;
        closesocket(socket);
        Err(error)
    }
}

fn read_until_closed(socket: SOCKET, events: &Events) {
    let mut buffer = [0u8; 1024];
    loop {
        // SAFETY: the socket stays open until this thread closes it.
        let count = unsafe { recv(socket, &mut buffer, SEND_RECV_FLAGS(0)) };
        match usize::try_from(count) {
            Ok(count @ 1..) => events(LinkEvent::Data(buffer[..count].to_vec())),
            _ => return,
        }
    }
}

impl Link for BluetoothLink {
    fn write(&self, bytes: Vec<u8>) {
        let guard = self.socket.lock().unwrap();
        let Some(socket) = *guard else { return };
        let mut rest = &bytes[..];
        while !rest.is_empty() {
            // SAFETY: the lock keeps the socket from being closed meanwhile.
            let sent = unsafe { send(socket, rest, SEND_RECV_FLAGS(0)) };
            match usize::try_from(sent) {
                Ok(sent @ 1..) => rest = &rest[sent..],
                _ => return log("write failed"),
            }
        }
    }

    fn paired(&self) -> Vec<Paired> {
        paired_devices()
            .into_iter()
            .filter(|d| !d.connected && d.looks_like_earbuds())
            .map(|d| Paired { name: d.name, address: format_address(d.address) })
            .collect()
    }

    fn connect_paired(&self, address: &str) -> bool {
        let Some(device) = paired_devices().into_iter().find(|d| format_address(d.address) == address) else {
            return false;
        };
        let reconnected = reconnect_audio(&device.name);
        if let Err(error) = &reconnected {
            log(&format!("could not ask {} to connect: {error}", device.name));
        }
        if let Some(wake) = &self.wake {
            let _ = wake.send(());
        }
        reconnected.unwrap_or(false)
    }

    fn stop(&mut self) {
        self.wake = None;
        if let Some(socket) = *self.socket.lock().unwrap() {
            // SAFETY: the lock keeps the socket from being closed meanwhile.
            unsafe { shutdown(socket, SD_BOTH) };
        }
        // Usually instant. A connection attempt in progress can't be interrupted;
        // Windows closes that socket when the process ends.
        let _ = self.finished.recv_timeout(Duration::from_millis(600));
    }
}

/// Asks the Bluetooth audio driver to connect, like the Connect button in
/// Windows Settings. False when no audio endpoint has this device's name.
fn reconnect_audio(name: &str) -> windows::core::Result<bool> {
    let mut asked = false;
    // SAFETY: standard COM calls on this thread; the property and its size match.
    unsafe {
        // The UI thread already uses COM; the result only says how.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints =
            enumerator.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0))?;
        for i in 0..endpoints.GetCount()? {
            let endpoint = endpoints.Item(i)?;
            let title = endpoint.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            if !title.contains(name) {
                continue;
            }
            let ask = || -> windows::core::Result<()> {
                let topology: IDeviceTopology = endpoint.Activate(CLSCTX_ALL, None)?;
                let part: IPart = topology.GetConnector(0)?.GetConnectedTo()?.cast()?;
                let id = part.GetTopologyObject()?.GetDeviceId()?;
                let filter_id = HSTRING::from_wide(id.as_wide());
                CoTaskMemFree(Some(id.0.cast()));
                let control: IKsControl = enumerator.GetDevice(&filter_id)?.Activate(CLSCTX_ALL, None)?;
                let mut property = KSIDENTIFIER::default();
                property.Anonymous.Anonymous.Set = KSPROPSETID_BtAudio;
                property.Anonymous.Anonymous.Id = KSPROPERTY_ONESHOT_RECONNECT.0 as u32;
                property.Anonymous.Anonymous.Flags = KSPROPERTY_TYPE_GET;
                let mut returned = 0;
                control.KsProperty(&property, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut returned)
            };
            match ask() {
                Ok(()) => asked = true,
                Err(error) => log(&format!("reconnect {title}: {error}")),
            }
        }
    }
    Ok(asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_format() {
        assert_eq!(format_address(0x2CBE_EB01_020A), "2C:BE:EB:01:02:0A");
        assert_eq!(size_of::<SOCKADDR_BTH>(), 30);
    }

    /// Must not crash without a Bluetooth radio, as on CI machines.
    #[test]
    fn listing_devices_works_without_a_radio() {
        paired_devices();
    }
}
