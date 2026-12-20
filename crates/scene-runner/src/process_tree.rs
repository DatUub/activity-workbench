// SPDX-License-Identifier: GPL-3.0-or-later
//! Process-tree helpers, XEL graceful stop-file writer, privacy-safe
//! foreground sampling (ZERO window titles), and Windows DLL injection.

use crate::adapter::{FocusSample, RunnerError};
use std::path::Path;

/// Write `stop\n` to `XEL_STOP_FILE` before any deadline kill.
pub fn write_xel_stop_file(stop_file: &Path) -> Result<(), RunnerError> {
    if let Some(parent) = stop_file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| RunnerError::Io(e.to_string()))?;
        }
    }
    std::fs::write(stop_file, b"stop\n").map_err(|e| RunnerError::Io(e.to_string()))
}

/// Pure ratio of samples where the target game process held foreground focus.
pub fn compute_effective_fg_ratio(samples: &[FocusSample]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let fg = samples.iter().filter(|s| s.is_game_fg).count();
    fg as f32 / samples.len() as f32
}

/// Pure exact-name stray filter (case-insensitive). Never matches substrings
/// such as `PresentMonService.exe` when filtering for `PresentMon.exe`.
pub fn filter_stray_names<'a>(running: &'a [(u32, String)], watched: &[&str]) -> Vec<(u32, String)> {
    let watched_lower: Vec<String> = watched.iter().map(|s| s.to_ascii_lowercase()).collect();
    running
        .iter()
        .filter(|(_, name)| watched_lower.contains(&name.to_ascii_lowercase()))
        .cloned()
        .collect()
}

#[cfg(windows)]
fn snapshot_processes() -> Result<Vec<(u32, u32, String)>, RunnerError> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|e| RunnerError::Process(format!("CreateToolhelp32Snapshot failed: {e}")))?;
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    let first = unsafe { Process32FirstW(snap, &mut entry) };
    if first.is_ok() {
        loop {
            let end = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            out.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
            if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snap) };
    Ok(out)
}

#[cfg(windows)]
pub fn child_pids_of(root_pid: u32) -> Result<Vec<u32>, RunnerError> {
    let procs = snapshot_processes()?;
    let mut tree = Vec::new();
    let mut stack = vec![root_pid];
    while let Some(parent) = stack.pop() {
        for &(pid, ppid, _) in &procs {
            if ppid == parent && pid != root_pid && !tree.contains(&pid) {
                tree.push(pid);
                stack.push(pid);
            }
        }
    }
    tree.sort();
    Ok(tree)
}

#[cfg(not(windows))]
pub fn child_pids_of(_root_pid: u32) -> Result<Vec<u32>, RunnerError> {
    Ok(Vec::new())
}

#[cfg(windows)]
pub fn check_stray_processes(exact_names: &[&str]) -> Result<Vec<(u32, String)>, RunnerError> {
    let procs: Vec<(u32, String)> = snapshot_processes()?
        .into_iter()
        .map(|(pid, _, name)| (pid, name))
        .collect();
    Ok(filter_stray_names(&procs, exact_names))
}

#[cfg(not(windows))]
pub fn check_stray_processes(_exact_names: &[&str]) -> Result<Vec<(u32, String)>, RunnerError> {
    Ok(Vec::new())
}

/// Privacy-safe foreground check: records `(t_secs, hwnd, pid, is_game_fg)` ONLY.
/// Never calls `GetWindowTextW`.
#[cfg(windows)]
pub fn sample_foreground(target_pids: &[u32], elapsed_secs: f64) -> FocusSample {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let hwnd = unsafe { GetForegroundWindow() };
    let mut pid: u32 = 0;
    if !hwnd.0.is_null() {
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    }
    let is_game_fg = pid != 0 && target_pids.contains(&pid);
    FocusSample {
        t_secs: elapsed_secs,
        hwnd: hwnd.0 as usize as u64,
        pid,
        is_game_fg,
    }
}

#[cfg(not(windows))]
pub fn sample_foreground(_target_pids: &[u32], elapsed_secs: f64) -> FocusSample {
    FocusSample {
        t_secs: elapsed_secs,
        hwnd: 0,
        pid: 0,
        is_game_fg: false,
    }
}

/// Inject `dll_path` into `pid` via `CreateRemoteThread(LoadLibraryW)`.
#[cfg(windows)]
pub fn inject_dll_create_remote_thread(pid: u32, dll_path: &Path) -> Result<(), RunnerError> {
    use std::ffi::c_void;
    use windows::core::{s, w};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::Memory::{
        VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
    };
    use windows::Win32::System::Threading::{
        CreateRemoteThread, OpenProcess, WaitForSingleObject, PROCESS_CREATE_THREAD,
        PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
    };

    let mut wide: Vec<u16> = dll_path.to_string_lossy().encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_WRITE
        | PROCESS_VM_READ;
    let proc_handle = unsafe { OpenProcess(access, false, pid) }
        .map_err(|e| RunnerError::Process(format!("OpenProcess({pid}) failed: {e}")))?;

    let remote = unsafe {
        VirtualAllocEx(
            proc_handle,
            None,
            byte_len,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    if remote.is_null() {
        let _ = unsafe { CloseHandle(proc_handle) };
        return Err(RunnerError::Process("VirtualAllocEx returned null".to_string()));
    }

    let write_res = unsafe {
        windows::Win32::System::Diagnostics::Debug::WriteProcessMemory(
            proc_handle,
            remote,
            wide.as_ptr() as *const c_void,
            byte_len,
            None,
        )
    };
    if let Err(e) = write_res {
        let _ = unsafe { VirtualFreeEx(proc_handle, remote, 0, MEM_RELEASE) };
        let _ = unsafe { CloseHandle(proc_handle) };
        return Err(RunnerError::Process(format!("WriteProcessMemory failed: {e}")));
    }

    let k32 = unsafe { GetModuleHandleW(w!("kernel32.dll")) }.map_err(|e| {
        let _ = unsafe { VirtualFreeEx(proc_handle, remote, 0, MEM_RELEASE) };
        let _ = unsafe { CloseHandle(proc_handle) };
        RunnerError::Process(format!("GetModuleHandleW(kernel32) failed: {e}"))
    })?;
    let load_lib = unsafe { GetProcAddress(k32, s!("LoadLibraryW")) }.ok_or_else(|| {
        let _ = unsafe { VirtualFreeEx(proc_handle, remote, 0, MEM_RELEASE) };
        let _ = unsafe { CloseHandle(proc_handle) };
        RunnerError::Process("GetProcAddress(LoadLibraryW) returned None".to_string())
    })?;
    let start_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
        unsafe { std::mem::transmute(load_lib) };

    let thread =
        unsafe { CreateRemoteThread(proc_handle, None, 0, Some(start_fn), Some(remote), 0, None) }
            .map_err(|e| {
                let _ = unsafe { VirtualFreeEx(proc_handle, remote, 0, MEM_RELEASE) };
                let _ = unsafe { CloseHandle(proc_handle) };
                RunnerError::Process(format!("CreateRemoteThread failed: {e}"))
            })?;

    unsafe { WaitForSingleObject(thread, 10_000) };
    let _ = unsafe { CloseHandle(thread) };
    let _ = unsafe { VirtualFreeEx(proc_handle, remote, 0, MEM_RELEASE) };
    let _ = unsafe { CloseHandle(proc_handle) };
    Ok(())
}
