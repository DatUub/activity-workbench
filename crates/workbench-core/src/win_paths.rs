// SPDX-License-Identifier: GPL-3.0-or-later
//! Helpers for resolving trusted Windows system binaries from `System32` /
//! `%SystemRoot%` instead of relying on bare executable names that Windows
//! searches in the application directory before `System32`.

use std::path::PathBuf;

/// Resolve a relative path under the Windows `System32` directory via
/// `GetSystemDirectoryW` (falling back to `%SystemRoot%\System32` or
/// `C:\Windows\System32` if the Win32 call fails).
#[cfg(windows)]
pub fn windows_system32_binary(rel: &str) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }

    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let base = if len > 0 && len < buf.len() {
        PathBuf::from(OsString::from_wide(&buf[..len]))
    } else if let Some(root) = std::env::var_os("SystemRoot") {
        PathBuf::from(root).join("System32")
    } else {
        PathBuf::from(r"C:\Windows\System32")
    };
    if rel.is_empty() {
        base
    } else {
        base.join(rel)
    }
}

/// Non-Windows stub (callers guard Windows-specific spawns with `#[cfg(windows)]`).
#[cfg(not(windows))]
pub fn windows_system32_binary(rel: &str) -> PathBuf {
    PathBuf::from(rel)
}

/// Resolve a relative path under the Windows root directory (`%SystemRoot%`,
/// e.g. `explorer.exe`).
#[cfg(windows)]
pub fn windows_root_binary(rel: &str) -> PathBuf {
    let sys32 = windows_system32_binary("");
    let base = sys32
        .parent()
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("SystemRoot").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    if rel.is_empty() {
        base
    } else {
        base.join(rel)
    }
}

/// Non-Windows stub (callers guard Windows-specific spawns with `#[cfg(windows)]`).
#[cfg(not(windows))]
pub fn windows_root_binary(rel: &str) -> PathBuf {
    PathBuf::from(rel)
}
