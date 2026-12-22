//! macOS Keychain: общий пароль со службой «Voxly/<provider>».
use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

const ACCOUNT: &str = "voxly";

pub fn read(target: &str) -> Option<String> {
    get_generic_password(target, ACCOUNT).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

pub fn write(target: &str, key: &str) -> Result<(), String> {
    set_generic_password(target, ACCOUNT, key.as_bytes()).map_err(|e| format!("Keychain write failed: {e}"))
}

pub fn delete(target: &str) {
    let _ = delete_generic_password(target, ACCOUNT);
}
