//! Wireless devices coming and going, and their batteries. From Islet's `BluetoothBattery.cs` and
//! `SystemStatus.cs`. Devices with a USB receiver of their own don't tell Windows, so they're missing.

use crate::{Heard, WM_NEWS, post};
use islet_core::alerts::{Battery, Change, Kind, merge};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids,
};
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher};
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{GUID, HSTRING, IInspectable, Interface, Ref, Result, RuntimeType};
use windows_collections::IIterable;

/// The level Windows shows in its own settings, which devices report as headphones.
const LEVEL: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
/// Parts of one device have the same container, but its Bluetooth part has it under another name.
const CONTAINER: &str = "System.Devices.ContainerId";
const BLUETOOTH_CONTAINER: &str = "System.Devices.Aep.ContainerId";

/// Tells of devices connecting and disconnecting, for the life of the program.
pub fn watch(heard: &Sender<Heard>) {
    for connected in [ordinary, low_energy] {
        // Without Bluetooth there's nothing to tell.
        if let Ok(watcher) = connected().and_then(|devices| tell_of(&devices, heard.clone())) {
            std::mem::forget(watcher);
        }
    }
}

fn ordinary() -> Result<HSTRING> {
    BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)
}

fn low_energy() -> Result<HSTRING> {
    BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)
}

/// The events come on Windows' own threads. It needs all four to follow devices as they change.
/// https://learn.microsoft.com/en-us/uwp/api/windows.devices.enumeration.devicewatcher
fn tell_of(devices: &HSTRING, heard: Sender<Heard>) -> Result<DeviceWatcher> {
    #[derive(Default)]
    struct Known {
        /// Those from before are known now, so the next is news.
        ready: bool,
        names: Vec<(HSTRING, String)>,
    }
    let watcher = DeviceInformation::CreateWatcherAqsFilter(devices)?;
    let known: Arc<Mutex<Known>> = Arc::default();
    fn lock(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
        known.lock().unwrap_or_else(PoisonError::into_inner)
    }
    let tell = move |name: String, change: Change| {
        let _ = heard.send(Heard::Device(name, change));
        post(WM_NEWS, 0, 0);
    };
    let (ours, say) = (known.clone(), tell.clone());
    watcher.Added(&TypedEventHandler::new(move |_, device: Ref<DeviceInformation>| {
        let device = device.ok()?;
        let (id, name) = (device.Id()?, device.Name()?.to_string_lossy());
        let mut known = lock(&ours);
        known.names.push((id, name.clone()));
        if known.ready {
            say(name, Change::Connected);
        }
        Ok(())
    }))?;
    let ours = known.clone();
    watcher.Removed(&TypedEventHandler::new(move |_, device: Ref<DeviceInformationUpdate>| {
        let id = device.ok()?.Id()?;
        let mut known = lock(&ours);
        let place = known.names.iter().position(|n| n.0 == id);
        if let Some(place) = place {
            let name = known.names.swap_remove(place).1;
            if known.ready {
                tell(name, Change::Disconnected);
            }
        }
        Ok(())
    }))?;
    watcher.Updated(&TypedEventHandler::new(|_, _| Ok(())))?;
    watcher.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
        lock(&known).ready = true;
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(watcher)
}

/// Asks every connected device for its battery, on a thread that ends after that, as some take
/// seconds to answer. They come through the channel, with `WM_NEWS`.
pub fn read_batteries(heard: &Sender<Heard>) {
    static READING: AtomicBool = AtomicBool::new(false);
    if READING.swap(true, Ordering::Relaxed) {
        return;
    }
    let heard = heard.clone();
    let work = move || {
        // SAFETY: undone below, on this same thread, after the last use.
        let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let mut found = reported().unwrap_or_default();
        found.extend(asked().unwrap_or_default());
        if ready {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
        READING.store(false, Ordering::Relaxed);
        let _ = heard.send(Heard::Batteries(merge(found)));
        post(WM_NEWS, 0, 0);
    };
    if thread::Builder::new().name("batteries".into()).spawn(work).is_err() {
        READING.store(false, Ordering::Relaxed);
    }
}

fn names(names: &[&str]) -> IIterable<HSTRING> {
    names.iter().map(|&n| HSTRING::from(n)).collect::<Vec<_>>().into()
}

fn property<T: RuntimeType + 'static>(device: &DeviceInformation, name: &str) -> Result<T> {
    let value: IInspectable = device.Properties()?.Lookup(&HSTRING::from(name))?;
    value.cast::<IReference<T>>()?.Value()
}

/// Levels that headphones gave to Windows. It keeps those of devices that are gone, and may call one
/// that's here absent, so only the ones in a connected device count.
fn reported() -> Result<Vec<Battery>> {
    let mut connected = vec![];
    for info in DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&ordinary()?, &names(&[BLUETOOTH_CONTAINER]))?.join()? {
        // With Bluetooth off, Windows may still list some, and then opening them fails.
        let opened = || -> Result<_> {
            let container: GUID = property(&info, BLUETOOTH_CONTAINER)?;
            let device = BluetoothDevice::FromIdAsync(&info.Id()?)?.join()?;
            let here = device.ConnectionStatus()? == BluetoothConnectionStatus::Connected;
            let class = device.ClassOfDevice()?;
            let kind = Kind::of_class(class.MajorClass()?.0, class.MinorClass()?.0);
            let _ = device.Close();
            Ok((here, container, info.Name()?.to_string_lossy(), kind))
        };
        connected.extend(opened().ok().filter(|d| d.0));
    }
    if connected.is_empty() {
        return Ok(vec![]);
    }
    let parts = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        &HSTRING::from(r#"System.Devices.DeviceInstanceId:~<"BTHENUM\""#),
        &names(&[LEVEL, CONTAINER]),
        DeviceInformationKind::Device,
    )?
    .join()?;
    let mut found = vec![];
    for part in parts {
        let (Ok(percent), Ok(container)) = (property::<u8>(&part, LEVEL), property::<GUID>(&part, CONTAINER)) else { continue };
        if let Some((_, _, name, kind)) = connected.iter().find(|d| d.1 == container) {
            let kind = if *kind == Kind::Other { Kind::Headphones } else { *kind };
            found.push(Battery { name: name.clone(), percent, kind });
        }
    }
    Ok(found)
}

/// Levels of Bluetooth LE devices, which answer themselves.
fn asked() -> Result<Vec<Battery>> {
    let mut found = vec![];
    for info in DeviceInformation::FindAllAsyncAqsFilter(&low_energy()?)?.join()? {
        // One that doesn't answer is no reason to miss the others.
        found.extend(ask(&info));
    }
    Ok(found)
}

fn ask(info: &DeviceInformation) -> Result<Battery> {
    let device = BluetoothLEDevice::FromIdAsync(&info.Id()?)?.join()?;
    let level = || -> Result<u8> {
        let cached = BluetoothCacheMode::Cached;
        let services = device.GetGattServicesForUuidWithCacheModeAsync(GattServiceUuids::Battery()?, cached)?.join()?;
        let service = services.Services()?.GetAt(0)?;
        let level = || -> Result<u8> {
            let values = service.GetCharacteristicsForUuidWithCacheModeAsync(GattCharacteristicUuids::BatteryLevel()?, cached)?;
            let value = values.join()?.Characteristics()?.GetAt(0)?;
            let read = value.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)?.join()?;
            if read.Status()? != GattCommunicationStatus::Success {
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
            DataReader::FromBuffer(&read.Value()?)?.ReadByte()
        };
        // Left open, either would keep the device connected.
        let level = level();
        let _ = service.Close();
        level
    };
    let read = level().and_then(|percent| {
        let own = device.Name()?.to_string_lossy();
        let name = if own.trim().is_empty() { info.Name()?.to_string_lossy() } else { own };
        let looks = device.Appearance()?;
        Ok(Battery { name, percent, kind: Kind::of_appearance(looks.Category()?, looks.SubCategory()?) })
    });
    let _ = device.Close();
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs Bluetooth, so it's only run by hand. Says how many, but not which.
    #[test]
    #[ignore]
    fn asks_real_devices() {
        // SAFETY: once on this thread, which ends with the test.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let start = std::time::Instant::now();
        println!("reported {:?}", reported().map(|b| b.len()));
        println!("asked {:?}, {:?} in all", asked().map(|b| b.len()), start.elapsed());
    }
}
