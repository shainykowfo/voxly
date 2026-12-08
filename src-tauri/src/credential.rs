//! Groq key storage in Windows Credential Manager.
use windows_sys::Win32::Security::Credentials::{CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};

pub const TARGET: &str = "io.github.shainykowfo.voxly/groq";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn write(target: &str, secret: &str) -> Result<(), String> {
    let mut name = wide(target);
    let mut blob = secret.as_bytes().to_vec();
    unsafe {
        let mut c: CREDENTIALW = std::mem::zeroed();
        c.Type = CRED_TYPE_GENERIC;
        c.TargetName = name.as_mut_ptr();
        c.CredentialBlob = blob.as_mut_ptr();
        c.CredentialBlobSize = blob.len() as u32;
        c.Persist = CRED_PERSIST_LOCAL_MACHINE;
        if CredWriteW(&c, 0) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

pub fn read(target: &str) -> Option<String> {
    let name = wide(target);
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
            return None;
        }
        let c = &*p;
        let secret = if c.CredentialBlob.is_null() {
            None
        } else {
            String::from_utf8(std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()).ok()
        };
        CredFree(p as _);
        secret
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

    #[test]
    fn roundtrip() {
        let t = "voxly-test/roundtrip";
        super::write(t, "gsk_test_value").unwrap();
        assert_eq!(super::read(t).as_deref(), Some("gsk_test_value"));
        unsafe { CredDeleteW(super::wide(t).as_ptr(), CRED_TYPE_GENERIC, 0) };
        assert_eq!(super::read(t), None);
    }
}
