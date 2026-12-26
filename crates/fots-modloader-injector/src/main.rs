//! Suspended-launch Win32 DLL injector supporting multiple DLLs, optional `Portable_Install`,
//! and optional clean `WM_CLOSE` shutdown timer.

#![cfg_attr(not(test), windows_subsystem = "windows")]

use core::ffi::c_void;
use std::env;
use std::path::{Path, PathBuf};
use std::process;
use windows_sys::Win32::Foundation::{
    BOOL, CloseHandle, GetLastError, HANDLE, HMODULE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};
use windows_sys::Win32::System::LibraryLoader::{
    DONT_RESOLVE_DLL_REFERENCES, GetModuleHandleW, GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH,
    LoadLibraryExW,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, CreateRemoteThread, GetExitCodeProcess, GetExitCodeThread,
    INFINITE, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, TerminateProcess,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, MB_ICONERROR, MB_OK, MessageBoxW, PostMessageW, WM_CLOSE,
};

#[derive(Debug, PartialEq, Eq)]
struct CliArgs {
    game: PathBuf,
    dlls: Vec<PathBuf>,
    wait_secs: Option<u64>,
}

fn parse_args<I: IntoIterator<Item = String>>(iter: I) -> Result<CliArgs, String> {
    let args: Vec<String> = iter.into_iter().collect();
    let mut game: Option<PathBuf> = None;
    let mut dlls: Vec<PathBuf> = Vec::new();
    let mut wait_secs: Option<u64> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--game" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "missing value for --game".to_string())?;
                game = Some(PathBuf::from(v));
            }
            "--dll" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "missing value for --dll".to_string())?;
                dlls.push(PathBuf::from(v));
            }
            "--wait-secs" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "missing value for --wait-secs".to_string())?;
                let secs: u64 = v
                    .parse()
                    .map_err(|_| format!("invalid integer for --wait-secs: {v}"))?;
                wait_secs = Some(secs);
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
        i += 1;
    }

    let game = match game {
        Some(g) => g,
        None => auto_find_game_exe().ok_or_else(|| "missing required --game <exe>".to_string())?,
    };
    if dlls.is_empty() {
        if let Some(loader) = auto_find_modloader_dll() {
            dlls.push(loader);
        } else {
            return Err("at least one --dll <path> is required".to_string());
        }
    }
    Ok(CliArgs {
        game,
        dlls,
        wait_secs,
    })
}

fn auto_find_game_exe() -> Option<PathBuf> {
    let exe_dir = env::current_exe().ok()?.parent()?.to_path_buf();
    exe_dir
        .ancestors()
        .take(4)
        .map(|dir| dir.join("Flight of the Swallow.exe"))
        .find(|p| p.is_file())
}

fn auto_find_modloader_dll() -> Option<PathBuf> {
    let exe_dir = env::current_exe().ok()?.parent()?.to_path_buf();
    let candidate = exe_dir.join("modloader.dll");
    candidate.is_file().then_some(candidate)
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// Split a Win32-style argument string (such as `FOTS_UNITY_ARGS`) into tokens, preserving
/// double-quoted segments like `-logFile "C:\path with spaces\player_host.log"`.
fn split_win32_args(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;

    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    tokens.push(core::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        tokens.push(current);
    }
    tokens
}

fn quote_win32_arg(arg: &str) -> String {
    if arg.is_empty() || arg.chars().any(|c| c.is_whitespace() || c == '"') {
        let mut out = String::with_capacity(arg.len() + 2);
        out.push('"');
        let mut backslashes = 0usize;
        for ch in arg.chars() {
            match ch {
                '\\' => backslashes += 1,
                '"' => {
                    for _ in 0..(backslashes * 2 + 1) {
                        out.push('\\');
                    }
                    out.push('"');
                    backslashes = 0;
                }
                c => {
                    for _ in 0..backslashes {
                        out.push('\\');
                    }
                    backslashes = 0;
                    out.push(c);
                }
            }
        }
        for _ in 0..(backslashes * 2) {
            out.push('\\');
        }
        out.push('"');
        out
    } else {
        arg.to_string()
    }
}

/// Build the `CreateProcessW` command line for `game_abs`, optionally appending extra Unity
/// arguments from `FOTS_UNITY_ARGS` when non-empty.
fn build_game_command_line(game_abs: &Path, extra_args: Option<&str>) -> String {
    let mut cmd = format!("\"{}\"", game_abs.to_string_lossy());
    if let Some(raw) = extra_args {
        for tok in split_win32_args(raw) {
            cmd.push(' ');
            cmd.push_str(&quote_win32_arg(&tok));
        }
    }
    cmd
}

fn resolve_abs_path(p: &Path) -> Result<PathBuf, String> {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("current_dir failed: {e}"))?
            .join(p)
    };
    if !abs.exists() {
        return Err(format!("file not found: {}", abs.display()));
    }
    Ok(abs)
}

struct PreparedDll {
    path: PathBuf,
    file_name: String,
    portable_install_rva: Option<usize>,
}

unsafe fn prepare_dll(path: &Path) -> Result<PreparedDll, String> {
    unsafe {
        let abs = resolve_abs_path(path)?;
        let file_name = abs
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("invalid DLL filename: {}", abs.display()))?
            .to_string();

        let wide = wide_nul(&abs.to_string_lossy());
        let local: HMODULE = LoadLibraryExW(
            wide.as_ptr(),
            core::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH | DONT_RESOLVE_DLL_REFERENCES,
        );
        if local.is_null() {
            return Err(format!(
                "LoadLibraryExW({}) failed (err={})",
                abs.display(),
                GetLastError()
            ));
        }

        let portable_install_rva =
            GetProcAddress(local, c"Portable_Install".as_ptr().cast()).map(|proc| {
                let proc_addr = proc as usize;
                let base_addr = local as usize;
                proc_addr.saturating_sub(base_addr)
            });

        // Intentionally keep local handle mapped for the short lifetime of sdk-inject
        // (DllMain was never executed due to DONT_RESOLVE_DLL_REFERENCES).
        Ok(PreparedDll {
            path: abs,
            file_name,
            portable_install_rva,
        })
    }
}

unsafe fn remote_module_base(pid: u32, module_name: &str) -> Option<usize> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
        if snap.is_null() || snap == -1isize as HANDLE {
            return None;
        }
        let mut entry: MODULEENTRY32W = core::mem::zeroed();
        entry.dwSize = core::mem::size_of::<MODULEENTRY32W>() as u32;

        let mut found = None;
        if Module32FirstW(snap, &mut entry) != 0 {
            loop {
                let nul_pos = entry
                    .szModule
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szModule.len());
                let name = String::from_utf16_lossy(&entry.szModule[..nul_pos]);
                if name.eq_ignore_ascii_case(module_name) {
                    found = Some(entry.modBaseAddr as usize);
                    break;
                }
                if Module32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

unsafe fn inject_one_dll(
    process_handle: HANDLE,
    pid: u32,
    dll: &PreparedDll,
) -> Result<(), String> {
    unsafe {
        let path_wide = wide_nul(&dll.path.to_string_lossy());
        let byte_len = path_wide.len() * core::mem::size_of::<u16>();

        let remote_buf = VirtualAllocEx(
            process_handle,
            core::ptr::null(),
            byte_len,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if remote_buf.is_null() {
            return Err(format!(
                "VirtualAllocEx failed for {} (err={})",
                dll.file_name,
                GetLastError()
            ));
        }

        let mut written: usize = 0;
        let write_ok = WriteProcessMemory(
            process_handle,
            remote_buf,
            path_wide.as_ptr() as *const c_void,
            byte_len,
            &mut written,
        );
        if write_ok == 0 {
            VirtualFreeEx(process_handle, remote_buf, 0, MEM_RELEASE);
            return Err(format!(
                "WriteProcessMemory failed for {} (err={})",
                dll.file_name,
                GetLastError()
            ));
        }

        let k32 = GetModuleHandleW(wide_nul("kernel32.dll").as_ptr());
        let load_lib_proc = GetProcAddress(k32, c"LoadLibraryW".as_ptr().cast())
            .ok_or_else(|| "missing kernel32!LoadLibraryW".to_string())?;
        let start_routine: unsafe extern "system" fn(*mut c_void) -> u32 =
            core::mem::transmute(load_lib_proc);

        let thread = CreateRemoteThread(
            process_handle,
            core::ptr::null(),
            0,
            Some(start_routine),
            remote_buf,
            0,
            core::ptr::null_mut(),
        );
        if thread.is_null() {
            VirtualFreeEx(process_handle, remote_buf, 0, MEM_RELEASE);
            return Err(format!(
                "CreateRemoteThread(LoadLibraryW) failed for {} (err={})",
                dll.file_name,
                GetLastError()
            ));
        }

        let wait_rc = WaitForSingleObject(thread, 15_000);
        let mut exit_code: u32 = 0;
        if wait_rc == WAIT_OBJECT_0 {
            GetExitCodeThread(thread, &mut exit_code);
        }
        CloseHandle(thread);
        VirtualFreeEx(process_handle, remote_buf, 0, MEM_RELEASE);

        if wait_rc != WAIT_OBJECT_0 || exit_code == 0 {
            return Err(format!(
                "LoadLibraryW failed or timed out for {} (wait=0x{wait_rc:08X}, exit=0x{exit_code:08X})",
                dll.file_name
            ));
        }
        println!(
            "Injected {} (low32 handle 0x{exit_code:08X})",
            dll.file_name
        );

        if let Some(rva) = dll.portable_install_rva {
            let remote_base = remote_module_base(pid, &dll.file_name).ok_or_else(|| {
                format!(
                    "failed to resolve 64-bit remote module base for {}",
                    dll.file_name
                )
            })?;
            let remote_install = remote_base + rva;
            let install_routine: unsafe extern "system" fn(*mut c_void) -> u32 =
                core::mem::transmute(remote_install);
            let install_thread = CreateRemoteThread(
                process_handle,
                core::ptr::null(),
                0,
                Some(install_routine),
                core::ptr::null(),
                0,
                core::ptr::null_mut(),
            );
            if install_thread.is_null() {
                return Err(format!(
                    "CreateRemoteThread(Portable_Install) failed for {} (err={})",
                    dll.file_name,
                    GetLastError()
                ));
            }
            // Wait indefinitely so interactive pre-launch dialogs (e.g. portable migration UI) never time out.
            let install_wait = WaitForSingleObject(install_thread, INFINITE);
            let mut install_rc: u32 = 0;
            if install_wait == WAIT_OBJECT_0 {
                GetExitCodeThread(install_thread, &mut install_rc);
            }
            CloseHandle(install_thread);

            if install_wait == WAIT_TIMEOUT {
                return Err(format!("Portable_Install timed out for {}", dll.file_name));
            }
            if install_rc == 0 {
                return Err(format!(
                    "Portable_Install returned FALSE for {}",
                    dll.file_name
                ));
            }
            println!(
                "Portable_Install succeeded for {} (base=0x{remote_base:X}, rva=0x{rva:X})",
                dll.file_name
            );
        }

        Ok(())
    }
}

struct CloseContext {
    pid: u32,
    sent: usize,
}

unsafe extern "system" fn enum_windows_close(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let ctx = &mut *(lparam as *mut CloseContext);
        let mut win_pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut win_pid);
        if win_pid == ctx.pid {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
            ctx.sent += 1;
        }
        1
    }
}

unsafe fn send_wm_close(pid: u32) -> usize {
    unsafe {
        let mut ctx = CloseContext { pid, sent: 0 };
        EnumWindows(
            Some(enum_windows_close),
            (&mut ctx as *mut CloseContext) as LPARAM,
        );
        ctx.sent
    }
}

fn run(cli: CliArgs) -> Result<(), String> {
    let game_abs = resolve_abs_path(&cli.game)?;
    let game_dir = game_abs
        .parent()
        .ok_or_else(|| format!("invalid game directory for {}", game_abs.display()))?;

    let mut prepared = Vec::with_capacity(cli.dlls.len());
    for dll in &cli.dlls {
        prepared.push(unsafe { prepare_dll(dll)? });
    }

    let app_wide = wide_nul(&game_abs.to_string_lossy());
    let extra_unity_args = env::var("FOTS_UNITY_ARGS").ok();
    let cmd_line = build_game_command_line(&game_abs, extra_unity_args.as_deref());
    let mut cmd_wide = wide_nul(&cmd_line);
    let cwd_wide = wide_nul(&game_dir.to_string_lossy());

    let mut si: STARTUPINFOW = unsafe { core::mem::zeroed() };
    si.cb = core::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { core::mem::zeroed() };

    let created = unsafe {
        CreateProcessW(
            app_wide.as_ptr(),
            cmd_wide.as_mut_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            0,
            CREATE_SUSPENDED,
            core::ptr::null(),
            cwd_wide.as_ptr(),
            &si,
            &mut pi,
        )
    };
    if created == 0 {
        return Err(format!(
            "CreateProcessW({}) failed (err={})",
            game_abs.display(),
            unsafe { GetLastError() }
        ));
    }
    println!(
        "Launched {} suspended (pid={})",
        game_abs.display(),
        pi.dwProcessId
    );

    for dll in &prepared {
        if let Err(e) = unsafe { inject_one_dll(pi.hProcess, pi.dwProcessId, dll) } {
            unsafe {
                TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
            }
            return Err(e);
        }
    }

    unsafe {
        ResumeThread(pi.hThread);
        CloseHandle(pi.hThread);
    }
    println!("Resumed game process (pid={})", pi.dwProcessId);

    if let Some(secs) = cli.wait_secs {
        let timeout_ms = (secs.saturating_mul(1000)).min(u32::MAX as u64) as u32;
        println!("Waiting {secs}s before sending WM_CLOSE...");
        let wait_rc = unsafe { WaitForSingleObject(pi.hProcess, timeout_ms) };
        if wait_rc == WAIT_TIMEOUT {
            let sent = unsafe { send_wm_close(pi.dwProcessId) };
            println!(
                "Sent WM_CLOSE to {sent} window(s) of pid={}",
                pi.dwProcessId
            );
            let close_wait = unsafe { WaitForSingleObject(pi.hProcess, 15_000) };
            if close_wait == WAIT_OBJECT_0 {
                let mut code: u32 = 0;
                unsafe { GetExitCodeProcess(pi.hProcess, &mut code) };
                println!("Game exited cleanly after WM_CLOSE (code={code})");
            } else {
                println!("Game still running 15s after WM_CLOSE");
            }
        } else if wait_rc == WAIT_OBJECT_0 {
            let mut code: u32 = 0;
            unsafe { GetExitCodeProcess(pi.hProcess, &mut code) };
            println!("Game exited early (code={code})");
        }
    } else {
        // Interactive launch: exit launcher cleanly once the game is resumed.
    }

    unsafe {
        CloseHandle(pi.hProcess);
    }
    Ok(())
}

fn show_error_dialog(msg: &str) {
    let title = wide_nul("FotS_Modded");
    let body = wide_nul(msg);
    unsafe {
        MessageBoxW(
            core::ptr::null_mut(),
            body.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn main() {
    let cli = match parse_args(env::args()) {
        Ok(c) => c,
        Err(e) => {
            let msg = format!(
                "{e}\n\nUsage: FotS_Modded.exe [--game <exe>] [--dll <path>] [--wait-secs N]"
            );
            eprintln!("Error: {msg}");
            if env::args().len() <= 1 {
                show_error_dialog(&msg);
            }
            process::exit(2);
        }
    };

    let interactive = cli.wait_secs.is_none();
    if let Err(e) = run(cli) {
        eprintln!("FotS_Modded failed: {e}");
        if interactive {
            show_error_dialog(&e);
        }
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiple_dlls_and_wait_secs() {
        let parsed = parse_args([
            "sdk-inject".to_string(),
            "--game".to_string(),
            "game.exe".to_string(),
            "--dll".to_string(),
            "portable.dll".to_string(),
            "--dll".to_string(),
            "sdk_smoke.dll".to_string(),
            "--wait-secs".to_string(),
            "15".to_string(),
        ])
        .expect("parse_args failed");

        assert_eq!(parsed.game, PathBuf::from("game.exe"));
        assert_eq!(
            parsed.dlls,
            vec![
                PathBuf::from("portable.dll"),
                PathBuf::from("sdk_smoke.dll")
            ]
        );
        assert_eq!(parsed.wait_secs, Some(15));
    }

    #[test]
    fn rejects_missing_required_flags() {
        assert!(parse_args(["sdk-inject".to_string()]).is_err());
        assert!(
            parse_args([
                "sdk-inject".to_string(),
                "--game".to_string(),
                "game.exe".to_string()
            ])
            .is_err()
        );
    }

    #[test]
    fn build_game_command_line_preserves_default_and_appends_quoted_unity_args() {
        let exe = Path::new(r"C:\Games\Flight of the Swallow\Flight of the Swallow.exe");
        assert_eq!(
            build_game_command_line(exe, None),
            r#""C:\Games\Flight of the Swallow\Flight of the Swallow.exe""#
        );
        assert_eq!(
            build_game_command_line(exe, Some("   ")),
            r#""C:\Games\Flight of the Swallow\Flight of the Swallow.exe""#
        );

        let extra = r#"-screen-fullscreen 0 -screen-width 960 -screen-height 540 -popupwindow -logFile "C:\Logs\run 1\player_host.log""#;
        let built = build_game_command_line(exe, Some(extra));
        assert_eq!(
            built,
            r#""C:\Games\Flight of the Swallow\Flight of the Swallow.exe" -screen-fullscreen 0 -screen-width 960 -screen-height 540 -popupwindow -logFile "C:\Logs\run 1\player_host.log""#
        );
    }

    #[test]
    fn bundled_fots_icon_contains_all_expected_resolutions() {
        let ico_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("fots.ico");
        let ico = std::fs::read(&ico_path).expect("assets/fots.ico must exist");
        assert!(ico.len() >= 6);
        assert_eq!(u16::from_le_bytes([ico[0], ico[1]]), 0);
        assert_eq!(u16::from_le_bytes([ico[2], ico[3]]), 1);
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        assert_eq!(count, 9);

        let mut dims: Vec<u16> = (0..count)
            .map(|i| {
                let off = 6 + i * 16;
                let w = ico[off];
                if w == 0 { 256 } else { u16::from(w) }
            })
            .collect();
        dims.sort_unstable();
        assert_eq!(dims, vec![16, 24, 32, 48, 64, 96, 128, 192, 256]);
    }
}
