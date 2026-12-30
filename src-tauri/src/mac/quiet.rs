use std::ffi::c_void;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectHasProperty(id: u32, a: *const Address) -> u8;
    fn AudioObjectGetPropertyData(id: u32, a: *const Address, qsize: u32, q: *const c_void, size: *mut u32, out: *mut c_void) -> i32;
    fn AudioObjectSetPropertyData(id: u32, a: *const Address, qsize: u32, q: *const c_void, size: u32, data: *const c_void) -> i32;
}

const SYSTEM: u32 = 1;
const OUTPUT: Address = Address { selector: u32::from_be_bytes(*b"dOut"), scope: u32::from_be_bytes(*b"glob"), element: 0 };
const MUTE: Address = Address { selector: u32::from_be_bytes(*b"mute"), scope: u32::from_be_bytes(*b"outp"), element: 0 };

fn get(id: u32, a: &Address) -> Result<u32, String> {
    let (mut v, mut size) = (0u32, 4u32);
    match unsafe { AudioObjectGetPropertyData(id, a, 0, std::ptr::null(), &mut size, &mut v as *mut u32 as *mut c_void) } {
        0 => Ok(v),
        e => Err(format!("CoreAudio {e}")),
    }
}

fn set(id: u32, on: u32) -> i32 {
    unsafe { AudioObjectSetPropertyData(id, &MUTE, 0, std::ptr::null(), 4, &on as *const u32 as *const c_void) }
}

/// Выключить звук вывода по умолчанию. None — он уже выключен или у устройства нет такой кнопки (HDMI).
pub fn mute() -> Result<Option<String>, String> {
    let id = get(SYSTEM, &OUTPUT)?;
    if unsafe { AudioObjectHasProperty(id, &MUTE) } == 0 || get(id, &MUTE)? != 0 {
        return Ok(None);
    }
    match set(id, 1) {
        0 => Ok(Some(id.to_string())),
        e => Err(format!("CoreAudio {e}")),
    }
}

pub fn unmute(dev: &str) {
    if let Ok(id) = dev.trim().parse() {
        set(id, 0);
    }
}
