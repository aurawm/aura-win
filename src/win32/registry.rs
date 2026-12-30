//! What Windows keeps for the user.

use std::ffi::c_void;

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, RegGetValueW};

use super::wide;

pub fn check(result: WIN32_ERROR) -> std::io::Result<()> {
    match result {
        ERROR_SUCCESS => Ok(()),
        code => Err(std::io::Error::from_raw_os_error(code as i32)),
    }
}

/// What is stored under this name in a key of the user, if there is anything.
pub fn read(key: &str, name: &str, kind: REG_ROUTINE_FLAGS) -> Result<Option<Vec<u16>>> {
    let (path, name) = (wide(key), wide(name));
    let get = |data: *mut c_void, size: &mut u32| {
        // SAFETY: both texts end with a zero. Windows writes no more than `size` bytes, which
        // is how many there are, and only says how many it takes if there are none.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                kind,
                std::ptr::null_mut(),
                data,
                size,
            )
        }
    };
    let mut size = 0;
    match get(std::ptr::null_mut(), &mut size) {
        ERROR_FILE_NOT_FOUND => return Ok(None),
        result => check(result).with_context(|| format!("cannot read {key}"))?,
    }
    let mut data = vec![0_u16; (size as usize).div_ceil(size_of::<u16>())];
    check(get(data.as_mut_ptr().cast(), &mut size))
        .with_context(|| format!("cannot read {key}"))?;
    Ok(Some(data))
}
