//! Starting at login: one value under the current user's `Run` key. No administrator rights and
//! nothing outside the user's own registry hive.

use crate::error::{Error, Result};
use std::path::Path;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "VanukuDictate";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open() -> Option<HKEY> {
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: valid NUL-terminated name and out-pointer.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            0,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            &mut key,
        )
    };
    (status == ERROR_SUCCESS).then_some(key)
}

/// The command that is run at login.
pub fn command_for(exe: &Path) -> String {
    format!("\"{}\" run", exe.display())
}

pub fn enabled() -> bool {
    let Some(key) = open() else {
        return false;
    };
    // SAFETY: valid key and value name; asking only whether the value exists.
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide(VALUE).as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    // SAFETY: closing the key opened above.
    unsafe { RegCloseKey(key) };
    status == ERROR_SUCCESS
}

pub fn set(enable: bool, exe: &Path) -> Result<()> {
    let key = open().ok_or_else(|| Error::Other("cannot open the Windows Run key".into()))?;
    let name = wide(VALUE);
    // SAFETY: valid key, NUL-terminated name, and a byte buffer of the stated length.
    let status = unsafe {
        if enable {
            let command = wide(&command_for(exe));
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                command.as_ptr().cast::<u8>(),
                (command.len() * 2) as u32,
            )
        } else {
            let status = RegDeleteValueW(key, name.as_ptr());
            // Turning it off when it was never on is not an error.
            if status == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND {
                ERROR_SUCCESS
            } else {
                status
            }
        }
    };
    // SAFETY: closing the key opened above.
    unsafe { RegCloseKey(key) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(Error::Other(format!(
            "changing the start-at-login setting failed (error {status})"
        )))
    }
}
