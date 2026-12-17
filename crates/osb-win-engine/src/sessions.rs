//! The programs that play on a device, and the volume Windows keeps for each of them.

use crate::device::{get_device_by_id, pwstr_to_string_and_free, DeviceError};
use windows::core::{implement, Interface};
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl,
    IAudioSessionControl2, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, ISimpleAudioVolume,
};
use windows::Win32::System::Com::CLSCTX_ALL;

#[implement(IAudioSessionNotification)]
struct OnNewSession(Box<dyn Fn() + Send + Sync>);

impl IAudioSessionNotification_Impl for OnNewSession_Impl {
    fn OnSessionCreated(&self, _: Option<&IAudioSessionControl>) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }
}

/// Watches one device. Belongs to the thread that opened it, which has to have initialized COM
/// (see [`crate::device::ComGuard`]).
pub struct Sessions {
    manager: IAudioSessionManager2,
    notification: IAudioSessionNotification,
}

impl Sessions {
    /// `on_new` is called from another thread as soon as a program starts to use the device, which
    /// is before anything of it can be heard.
    pub fn open(
        device_id: &str,
        on_new: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, DeviceError> {
        unsafe {
            let manager: IAudioSessionManager2 =
                get_device_by_id(device_id)?.Activate(CLSCTX_ALL, None)?;
            let notification: IAudioSessionNotification = OnNewSession(Box::new(on_new)).into();
            manager.RegisterSessionNotification(&notification)?;
            // Windows only starts to notify once someone has asked for the list.
            manager.GetSessionEnumerator()?.GetCount()?;
            Ok(Self { manager, notification })
        }
    }

    pub fn list(&self) -> Result<Vec<Session>, DeviceError> {
        unsafe {
            let all = self.manager.GetSessionEnumerator()?;
            let sessions = (0..all.GetCount()?).filter_map(|i| Session::read(all.GetSession(i).ok()?));
            Ok(sessions.collect())
        }
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        unsafe {
            let _ = self.manager.UnregisterSessionNotification(&self.notification);
        }
    }
}

pub struct Session {
    volume: ISimpleAudioVolume,
    /// Names the program and the device. Windows remembers the volume under it, even after the
    /// program has ended.
    pub key: String,
    pub process_id: u32,
    pub is_system_sounds: bool,
    pub is_playing: bool,
}

impl Session {
    unsafe fn read(control: IAudioSessionControl) -> Option<Self> {
        let state = control.GetState().ok()?;
        if state == AudioSessionStateExpired {
            return None;
        }
        let more: IAudioSessionControl2 = control.cast().ok()?;
        Some(Self {
            volume: control.cast().ok()?,
            key: pwstr_to_string_and_free(more.GetSessionIdentifier().ok()?),
            // Fails for sessions shared by several programs, which still have a first one.
            process_id: more.GetProcessId().unwrap_or(0),
            is_system_sounds: more.IsSystemSoundsSession() == S_OK,
            is_playing: state == AudioSessionStateActive,
        })
    }

    /// Position of the volume slider Windows shows for the program, from 0 to 1.
    pub fn volume(&self) -> Result<f32, DeviceError> {
        unsafe { Ok(self.volume.GetMasterVolume()?) }
    }

    pub fn set_volume(&self, volume: f32) -> Result<(), DeviceError> {
        unsafe { Ok(self.volume.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null())?) }
    }
}
