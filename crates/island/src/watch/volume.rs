//! The PC's volume and the player's own, and the volume keys. From Islet's `SystemStatus.cs` and
//! `VolumeController.cs`.

use crate::watch::media::program_of;
use crate::watch::smooth::shows_levels;
use crate::{WM_KEY, WM_SPEAKERS, WM_VOLUME, post};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use windows::Win32::Foundation::{LPARAM, LRESULT, PROPERTYKEY, WPARAM};
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, Interface, PCWSTR, Result, implement};

pub struct Speakers {
    devices: IMMDeviceEnumerator,
    /// The default speakers, if there are any.
    output: Option<IAudioEndpointVolume>,
    heard: IAudioEndpointVolumeCallback,
    /// The last volume known, to tell real changes from repeats.
    last: (f32, bool),
}

impl Speakers {
    /// Needs COM on this thread. From then on the window gets `WM_VOLUME` and `WM_SPEAKERS`.
    pub fn open() -> Result<Self> {
        // SAFETY: the callbacks only post messages, and Windows keeps them alive while registered.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let changes: IMMNotificationClient = Listener.into();
            devices.RegisterEndpointNotificationCallback(&changes)?;
            let mut speakers = Self { devices, output: None, heard: Listener.into(), last: (0.0, false) };
            speakers.follow_default();
            // For the life of the program.
            std::mem::forget(changes);
            Ok(speakers)
        }
    }

    /// Listens to the speakers that are now the default.
    pub fn follow_default(&mut self) {
        // SAFETY: registered below, on the same object.
        if let Some(old) = self.output.take() {
            let _ = unsafe { old.UnregisterControlChangeNotify(&self.heard) };
        }
        // Without speakers this fails, until Windows says there are some.
        self.output = self.default_speakers().ok();
    }

    fn default_speakers(&mut self) -> Result<IAudioEndpointVolume> {
        // SAFETY: plain calls on live objects.
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let output: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            self.last = (output.GetMasterVolumeLevelScalar()?, output.GetMute()?.as_bool());
            output.RegisterControlChangeNotify(&self.heard)?;
            Ok(output)
        }
    }

    /// What the default speakers are called.
    pub fn name(&self) -> Option<String> {
        /// PKEY_Device_FriendlyName
        const NAME: PROPERTYKEY =
            PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
        // SAFETY: plain calls on live objects.
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
            Some(device.OpenPropertyStore(STGM_READ).ok()?.GetValue(&NAME).ok()?.to_string())
        }
    }

    /// Whether what Windows reported is news.
    pub fn changed(&mut self, level: f32, muted: bool) -> bool {
        let same = (level - self.last.0).abs() < 0.002 && muted == self.last.1;
        if !same {
            self.last = (level, muted);
        }
        !same
    }

    /// Does what Windows would have done with a volume key.
    pub fn press(&self, key: u16) -> Result<()> {
        let Some(output) = &self.output else { return Ok(()) };
        // SAFETY: `output` is live; no caller is named in the events.
        unsafe {
            let muted = output.GetMute()?.as_bool();
            if key == VK_VOLUME_MUTE.0 {
                return output.SetMute(!muted, std::ptr::null());
            }
            if muted {
                output.SetMute(false, std::ptr::null())?;
            }
            if key == VK_VOLUME_UP.0 {
                output.VolumeStepUp(std::ptr::null())
            } else {
                output.VolumeStepDown(std::ptr::null())
            }
        }
    }

    /// Turns the volume of that player's program, or the PC's if it has none. Returns the new
    /// level and whether it's muted.
    pub fn turn(&self, by: f32, player: Option<&str>) -> Result<Option<(f32, bool)>> {
        if let Some(turned) = player.and_then(|p| self.turn_player(by, p).ok().flatten()) {
            return Ok(Some(turned));
        }
        let Some(output) = &self.output else { return Ok(None) };
        // SAFETY: as above.
        unsafe {
            let level = (output.GetMasterVolumeLevelScalar()? + by).clamp(0.0, 1.0);
            output.SetMasterVolumeLevelScalar(level, std::ptr::null())?;
            if by > 0.0 && output.GetMute()?.as_bool() {
                output.SetMute(false, std::ptr::null())?;
            }
            Ok(Some((level, output.GetMute()?.as_bool())))
        }
    }

    fn turn_player(&self, by: f32, player: &str) -> Result<Option<(f32, bool)>> {
        let mut turned: Option<(f32, bool)> = None;
        // SAFETY: as above.
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for i in 0..sessions.GetCount()? {
                let session: IAudioSessionControl2 = sessions.GetSession(i)?.cast()?;
                // One that belongs to several programs, or whose program is gone, isn't the player's.
                let program = session.GetProcessId().ok().and_then(program_of);
                if !program.is_some_and(|p| p.eq_ignore_ascii_case(player)) {
                    continue;
                }
                let volume: ISimpleAudioVolume = session.cast()?;
                let level = match turned {
                    Some((level, _)) => level,
                    None => (volume.GetMasterVolume()? + by).clamp(0.0, 1.0),
                };
                volume.SetMasterVolume(level, std::ptr::null())?;
                turned.get_or_insert((level, volume.GetMute()?.as_bool()));
            }
        }
        Ok(turned)
    }
}

/// Called on Windows' own threads, where the audio objects mustn't be used.
#[implement(IAudioEndpointVolumeCallback, IMMNotificationClient)]
struct Listener;

impl IAudioEndpointVolumeCallback_Impl for Listener_Impl {
    fn OnNotify(&self, change: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: Windows gives it for the length of this call.
        if let Some(change) = unsafe { change.as_ref() } {
            post(WM_VOLUME, change.fMasterVolume.to_bits() as usize, change.bMuted.as_bool() as isize);
        }
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if (flow, role) == (eRender, eMultimedia) {
            post(WM_SPEAKERS, 0, 0);
        }
        Ok(())
    }
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// While off, the keys go to Windows, which shows its own pop-up.
pub static TAKE_KEYS: AtomicBool = AtomicBool::new(false);

/// Windows 11's pop-up can't be hidden, so replacing it means catching the keys. This has its own
/// thread, as a slow hook delays every key press on the PC.
pub fn watch_keys() {
    // If no thread can be made, the keys keep working as usual.
    let _ = thread::Builder::new().name("keys".into()).spawn(|| {
        // SAFETY: the hook runs on this thread, only while it waits for messages here.
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else { return };
            if SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0).is_err() {
                return;
            }
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
        }
    });
}

extern "system" fn on_key(code: i32, what: WPARAM, key: LPARAM) -> LRESULT {
    // SAFETY: with a code of 0 or more, Windows gives a KBDLLHOOKSTRUCT for the length of this call.
    unsafe {
        if code >= 0 && TAKE_KEYS.load(Ordering::Relaxed) {
            let key = (*(key.0 as *const KBDLLHOOKSTRUCT)).vkCode as u16;
            if [VK_VOLUME_MUTE.0, VK_VOLUME_DOWN.0, VK_VOLUME_UP.0].contains(&key) && !shows_levels() {
                if [WM_KEYDOWN, WM_SYSKEYDOWN].contains(&(what.0 as u32)) {
                    post(WM_KEY, key.into(), 0);
                }
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, what, key)
    }
}
