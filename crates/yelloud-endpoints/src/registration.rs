//! Global Windows COM registration for the Yelloud APO and `DisableProtectedAudioDG` policy.

use crate::backup::{Backup, Original};
use crate::endpoint::{APO_CLSID, RENDER_ROOT};
use crate::registry::{Registry, Value};
use crate::{Attacher, Result};

pub(crate) const AUDIO_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio";
pub(crate) const PROTECTED_AUDIO: &str = "DisableProtectedAudioDG";
const APO_INTERFACE: &str = "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}";

impl<R: Registry> Attacher<R> {
    /// Lets the audio engine load effects that Microsoft has not certified.
    pub fn allow_uncertified_effects(&mut self) -> Result<()> {
        if self.backup.protected_audio.is_none() {
            let value = self.reg.get_dword(AUDIO_KEY, PROTECTED_AUDIO);
            self.backup.protected_audio = Some(Original { value });
            self.backup.save(&self.reg)?;
        }
        self.reg.create_key(AUDIO_KEY)?;
        self.reg.set(AUDIO_KEY, PROTECTED_AUDIO, &Value::Dword(1))?;
        Ok(())
    }

    pub fn restore_protected_audio(&mut self) -> Result<()> {
        match self.backup.protected_audio.take().map(|o| o.value) {
            Some(Some(v)) => self.reg.set(AUDIO_KEY, PROTECTED_AUDIO, &Value::Dword(v))?,
            Some(None) => self.reg.delete_value(AUDIO_KEY, PROTECTED_AUDIO)?,
            None => {}
        }
        Ok(())
    }

    pub fn is_registered(&self) -> bool {
        self.dll_path().is_some()
    }

    pub fn dll_path(&self) -> Option<String> {
        self.reg.get_str(
            &format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}\InprocServer32"),
            "",
        )
    }

    pub fn effects_allowed(&self) -> bool {
        self.reg.get_dword(AUDIO_KEY, PROTECTED_AUDIO) == Some(1)
    }

    /// Whether Windows can find this DLL and is allowed to load it.
    pub fn is_ready(&self, dll: &str) -> bool {
        self.effects_allowed()
            && self.dll_path().is_some_and(|p| p.eq_ignore_ascii_case(dll))
            && self.reg.exists(&apo_key())
    }

    pub fn register(&self, dll: &str) -> Result<()> {
        let text = |s: &str| Value::Str(s.into());
        let class = format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}");
        let server = format!(r"{class}\InprocServer32");
        self.reg.create_key(&server)?;
        self.reg.set(&class, "", &text("Yelloud System APO"))?;
        self.reg.set(&server, "", &text(dll))?;
        self.reg.set(&server, "ThreadingModel", &text("Both"))?;

        let apo = apo_key();
        self.reg.create_key(&apo)?;
        self.reg.set(&apo, "FriendlyName", &text("Yelloud System APO"))?;
        self.reg.set(&apo, "Copyright", &text("Yelloud Contributors"))?;
        self.reg.set(&apo, "APOInterface0", &text(APO_INTERFACE))?;
        for (name, value) in [
            ("MajorVersion", 1),
            ("MinorVersion", 0),
            // INPLACE | FRAMESPERSECOND_MUST_MATCH | BITSPERSAMPLE_MUST_MATCH
            ("Flags", 13),
            ("MinInputConnections", 1),
            ("MaxInputConnections", 1),
            ("MinOutputConnections", 1),
            ("MaxOutputConnections", 1),
            ("MaxInstances", u32::MAX),
            ("NumAPOInterfaces", 1),
        ] {
            self.reg.set(&apo, name, &Value::Dword(value))?;
        }
        Ok(())
    }

    pub fn unregister(&self) -> Result<()> {
        self.reg
            .delete_key(&format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}"))?;
        self.reg.delete_key(&apo_key())?;
        Ok(())
    }

    /// Drops all records. Only for the end of a complete uninstall.
    pub fn forget(self) -> Result<()> {
        Backup::erase(&self.reg)?;
        Ok(())
    }
}

/// Everything that has to stay the way we set it, as paths below `HKEY_LOCAL_MACHINE` and whether
/// their subkeys matter too. New and reconnected devices show up in the first one.
pub fn watched_keys() -> [(String, bool); 4] {
    [
        (RENDER_ROOT.to_string(), true),
        (AUDIO_KEY.to_string(), false),
        (format!(r"SOFTWARE\Classes\CLSID\{APO_CLSID}"), true),
        (apo_key(), true),
    ]
}

fn apo_key() -> String {
    format!(r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{APO_CLSID}")
}
