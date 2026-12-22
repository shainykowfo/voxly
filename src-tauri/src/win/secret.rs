//! Windows Credential Manager.
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Security::Credentials::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn read(target: &str) -> Option<String> {
    let target = wide(target);
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 || p.is_null() {
            return None;
        }
        let c = &*p;
        let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let s = String::from_utf8_lossy(blob).into_owned();
        CredFree(p as *const _);
        Some(s)
    }
}

pub fn write(target: &str, key: &str) -> Result<(), String> {
    let target = wide(target);
    let user = wide("voxly");
    let blob = key.as_bytes().to_vec();
    unsafe {
        let mut c: CREDENTIALW = std::mem::zeroed();
        c.Type = CRED_TYPE_GENERIC;
        c.TargetName = target.as_ptr() as *mut u16;
        c.UserName = user.as_ptr() as *mut u16;
        c.CredentialBlobSize = blob.len() as u32;
        c.CredentialBlob = blob.as_ptr() as *mut u8;
        c.Persist = CRED_PERSIST_LOCAL_MACHINE;
        c.LastWritten = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        if CredWriteW(&c, 0) == 0 {
            return Err(format!("Credential Manager write failed ({})", windows_sys::Win32::Foundation::GetLastError()));
        }
    }
    Ok(())
}

pub fn delete(target: &str) {
    let target = wide(target);
    unsafe {
        CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0);
    }
}
