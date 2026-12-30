use windows::core::{Result, HSTRING};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};

fn devices() -> Result<IMMDeviceEnumerator> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
}

fn volume(d: &IMMDevice) -> Result<IAudioEndpointVolume> {
    unsafe { d.Activate(CLSCTX_ALL, None) }
}

/// Выключить звук вывода по умолчанию. None — он уже выключен.
pub fn mute() -> Result<Option<String>> {
    unsafe {
        let d = devices()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let v = volume(&d)?;
        if v.GetMute()?.as_bool() {
            return Ok(None);
        }
        let raw = d.GetId()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const _));
        v.SetMute(true, std::ptr::null())?;
        Ok(Some(id))
    }
}

pub fn unmute(dev: &str) {
    let _ = (|| unsafe { volume(&devices()?.GetDevice(&HSTRING::from(dev))?)?.SetMute(false, std::ptr::null()) })();
}

#[cfg(test)]
pub fn muted() -> Result<bool> {
    unsafe { Ok(volume(&devices()?.GetDefaultAudioEndpoint(eRender, eConsole)?)?.GetMute()?.as_bool()) }
}
