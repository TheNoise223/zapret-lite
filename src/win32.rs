use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::windows::io::RawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED,
    ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE, HANDLE,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, DeleteService, OpenSCManagerW, OpenServiceW,
    QueryServiceStatus, SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS,
    SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcess, OpenProcessToken, TerminateProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
pub const AUTOSTART_TASK_NAME: &str = "ZapretLite";
const SERVICE_DELETE_ACCESS: u32 = 0x0001_0000;

pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn local_hms() -> String {
    let st = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
}

pub fn system32(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(name)
}

/// RAII Win32 Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
/// Guarantees `winws.exe` / `winws2.exe` cannot survive daemon crash or forced kill.
#[derive(Debug)]
pub struct JobObject {
    handle: HANDLE,
}

unsafe impl Send for JobObject {}
unsafe impl Sync for JobObject {}

impl JobObject {
    pub fn create() -> Result<Self, String> {
        let handle = unsafe { CreateJobObjectW(None, None) }
            .map_err(|e| format!("CreateJobObjectW: {e}"))?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

        let res = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(e) = res {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("SetInformationJobObject: {e}"));
        }
        Ok(Self { handle })
    }

    pub fn assign_raw_handle(&self, raw: RawHandle) -> Result<(), String> {
        unsafe { AssignProcessToJobObject(self.handle, HANDLE(raw)) }
            .map_err(|e| format!("AssignProcessToJobObject: {e}"))
    }

    pub fn terminate(&self, exit_code: u32) -> Result<(), String> {
        unsafe { TerminateJobObject(self.handle, exit_code) }
            .map_err(|e| format!("TerminateJobObject: {e}"))
    }
}

impl Drop for JobObject {
    fn drop(&mut self) {
        if !self.handle.is_invalid() && !self.handle.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Single-instance mutex guard.
pub struct SingleInstanceMutex {
    handle: HANDLE,
}

unsafe impl Send for SingleInstanceMutex {}

impl SingleInstanceMutex {
    pub fn try_acquire(name: &str) -> Option<Self> {
        let w = to_wide_null(name);
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(w.as_ptr())) }.ok()?;
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        }
        Some(Self { handle })
    }
}

impl Drop for SingleInstanceMutex {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

/// Returns `(working_set_mb, private_commit_mb)` for a given PID.
pub fn get_process_memory_mb(pid: u32) -> (f32, f32) {
    unsafe {
        let (handle, should_close) = if pid == std::process::id() {
            (GetCurrentProcess(), false)
        } else {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return (0.0, 0.0);
            };
            (h, true)
        };
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX::default();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = GetProcessMemoryInfo(
            handle,
            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        )
        .is_ok();
        if should_close {
            let _ = CloseHandle(handle);
        }
        if ok {
            let mb = 1024.0 * 1024.0;
            (
                (pmc.WorkingSetSize as f64 / mb) as f32,
                (pmc.PrivateUsage as f64 / mb) as f32,
            )
        } else {
            (0.0, 0.0)
        }
    }
}

pub fn find_processes_by_name(names: &[&str]) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let me = std::process::id();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W::default();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                if entry.th32ProcessID != me {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if names.iter().any(|n| exe.eq_ignore_ascii_case(n)) {
                        found.push((entry.th32ProcessID, exe));
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    found
}

pub fn kill_pid(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(h, 1).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

pub fn terminate_stale_engines(exclude_pid: Option<u32>) -> usize {
    let mut killed = 0;
    for (pid, _name) in find_processes_by_name(&["winws.exe", "winws2.exe"]) {
        if Some(pid) == exclude_pid {
            continue;
        }
        if kill_pid(pid) {
            killed += 1;
        }
    }
    killed
}

pub fn is_service_running(name: &str) -> bool {
    let w = to_wide_null(name);
    unsafe {
        let Ok(scm) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else {
            return false;
        };
        let Ok(svc) = OpenServiceW(scm, PCWSTR(w.as_ptr()), SERVICE_QUERY_STATUS) else {
            let _ = CloseServiceHandle(scm);
            return false;
        };
        let mut status = SERVICE_STATUS::default();
        let ok = QueryServiceStatus(svc, &mut status).is_ok();
        let _ = CloseServiceHandle(svc);
        let _ = CloseServiceHandle(scm);
        ok && (status.dwCurrentState == SERVICE_RUNNING
            || status.dwCurrentState == SERVICE_START_PENDING)
    }
}

pub fn repair_windivert_service() -> Result<String, String> {
    let w = to_wide_null("WinDivert");
    unsafe {
        let scm = OpenSCManagerW(None, None, SC_MANAGER_CONNECT)
            .map_err(|e| format!("OpenSCManagerW: {e}"))?;
        let svc_res = OpenServiceW(
            scm,
            PCWSTR(w.as_ptr()),
            SERVICE_QUERY_STATUS | SERVICE_STOP | SERVICE_DELETE_ACCESS,
        );
        let svc = match svc_res {
            Ok(h) => h,
            Err(_) => {
                let code = GetLastError();
                let _ = CloseServiceHandle(scm);
                if code == ERROR_SERVICE_DOES_NOT_EXIST {
                    return Ok(crate::i18n::tr(
                        "Служба WinDivert не зарегистрирована (чистое состояние).",
                        "WinDivert service is not registered (clean state).",
                    )
                    .into());
                }
                return Err(if crate::i18n::is_en() {
                    format!("OpenServiceW(WinDivert): code {}", code.0)
                } else {
                    format!("OpenServiceW(WinDivert): код {}", code.0)
                });
            }
        };

        let mut status = SERVICE_STATUS::default();
        if QueryServiceStatus(svc, &mut status).is_ok()
            && status.dwCurrentState != SERVICE_STOPPED
        {
            let _ = ControlService(svc, SERVICE_CONTROL_STOP, &mut status);
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(150));
                if QueryServiceStatus(svc, &mut status).is_ok()
                    && status.dwCurrentState == SERVICE_STOPPED
                {
                    break;
                }
            }
        }

        let del_res = DeleteService(svc);
        let del_err = GetLastError();
        let _ = CloseServiceHandle(svc);
        let _ = CloseServiceHandle(scm);

        match del_res {
            Ok(()) => Ok(crate::i18n::tr(
                "Служба WinDivert остановлена и удалена; движок пересоздаст её при следующем запуске.",
                "WinDivert service stopped and removed; the engine will recreate it on next start.",
            )
            .into()),
            Err(_) if del_err == ERROR_SERVICE_MARKED_FOR_DELETE => {
                Ok(crate::i18n::tr(
                    "WinDivert уже помечена к удалению (полностью очистится после перезагрузки).",
                    "WinDivert is already marked for deletion (completes after reboot).",
                )
                .into())
            }
            Err(e) => Err(format!("DeleteService(WinDivert): {e}")),
        }
    }
}

/// Creates a Named Pipe instance restricted to Built-in Administrators and SYSTEM.
pub struct PipeServer {
    handle: HANDLE,
}

unsafe impl Send for PipeServer {}

struct CachedSecurityDescriptor(usize);

fn cached_pipe_sd() -> io::Result<PSECURITY_DESCRIPTOR> {
    use std::sync::OnceLock;
    static SD: OnceLock<Result<CachedSecurityDescriptor, i32>> = OnceLock::new();
    let res = SD.get_or_init(|| {
        // Built-in Admins (BA) and SYSTEM (SY) get full access; unprivileged accounts blocked.
        let sddl_w = to_wide_null("D:P(A;;GA;;;BA)(A;;GA;;;SY)");
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl_w.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        };
        if ok.is_err() {
            let err = unsafe { GetLastError().0 as i32 };
            Err(err)
        } else {
            // Intentionally kept alive for process lifetime (single allocation).
            Ok(CachedSecurityDescriptor(sd.0 as usize))
        }
    });
    match res {
        Ok(c) => Ok(PSECURITY_DESCRIPTOR(c.0 as *mut c_void)),
        Err(code) => Err(io::Error::from_raw_os_error(*code)),
    }
}

impl PipeServer {
    pub fn create(pipe_name: &str) -> io::Result<Self> {
        let name_w = to_wide_null(pipe_name);
        let sd = cached_pipe_sd()?;

        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };

        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(name_w.as_ptr()),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                65_536,
                65_536,
                0,
                Some(&sa),
            )
        };

        if handle.is_invalid() || handle.0.is_null() {
            return Err(io::Error::last_os_error());
        }

        Ok(Self { handle })
    }

    pub fn connect(&self) -> io::Result<()> {
        let res = unsafe { ConnectNamedPipe(self.handle, None) };
        match res {
            Ok(()) => Ok(()),
            Err(_) => {
                let err = unsafe { GetLastError() };
                if err == ERROR_PIPE_CONNECTED {
                    Ok(())
                } else {
                    Err(io::Error::from_raw_os_error(err.0 as i32))
                }
            }
        }
    }

    pub fn read_line(&self) -> io::Result<String> {
        let mut data = Vec::with_capacity(512);
        let mut buf = [0u8; 4096];
        loop {
            let mut read = 0u32;
            let res = unsafe { ReadFile(self.handle, Some(&mut buf), Some(&mut read), None) };
            if res.is_err() && data.is_empty() {
                return Err(io::Error::last_os_error());
            }
            if read == 0 {
                break;
            }
            let slice = &buf[..read as usize];
            if let Some(pos) = slice.iter().position(|&b| b == b'\n') {
                data.extend_from_slice(&slice[..pos]);
                break;
            }
            data.extend_from_slice(slice);
            if data.len() > 2 * 1024 * 1024 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "request too large"));
            }
        }
        Ok(String::from_utf8_lossy(&data)
            .trim_start_matches('\u{FEFF}')
            .trim()
            .to_string())
    }

    pub fn write_line(&self, line: &str) -> io::Result<()> {
        let mut payload = Vec::with_capacity(line.len() + 1);
        payload.extend_from_slice(line.as_bytes());
        payload.push(b'\n');
        let mut written = 0u32;
        unsafe {
            WriteFile(self.handle, Some(&payload), Some(&mut written), None)
                .map_err(|_| io::Error::last_os_error())?;
            let _ = FlushFileBuffers(self.handle);
        }
        Ok(())
    }

    pub fn disconnect(&self) {
        unsafe {
            let _ = DisconnectNamedPipe(self.handle);
        }
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn is_autostart_enabled() -> bool {
    Command::new(system32("schtasks.exe"))
        .args(["/query", "/tn", AUTOSTART_TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn set_autostart(enable: bool, svc_exe: &Path) -> Result<bool, String> {
    if !enable {
        let _ = Command::new(system32("schtasks.exe"))
            .args(["/end", "/tn", AUTOSTART_TASK_NAME])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = Command::new(system32("schtasks.exe"))
            .args(["/delete", "/tn", AUTOSTART_TASK_NAME, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        return Ok(false);
    }

    let work_dir = svc_exe.parent().unwrap_or_else(|| Path::new("."));
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>zapret-lite</Author>
    <Description>zapret-lite lightweight DPI bypass daemon</Description>
    <URI>\{task}</URI>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <Delay>PT0S</Delay>
    </LogonTrigger>
  </Triggers>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>1</Priority>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>&quot;{exe}&quot;</Command>
      <Arguments>--autostart</Arguments>
      <WorkingDirectory>{wd}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>"#,
        task = AUTOSTART_TASK_NAME,
        exe = xml_escape(&svc_exe.to_string_lossy()),
        wd = xml_escape(&work_dir.to_string_lossy()),
    );

    let tmp_xml = std::env::temp_dir().join("zapret_lite_autostart.xml");
    // Write UTF-16LE with BOM so schtasks accepts Cyrillic paths (e.g. D:\УголокИИ\...).
    let mut utf16 = Vec::with_capacity(xml.len() * 2 + 2);
    utf16.extend_from_slice(&[0xFF, 0xFE]);
    for u in xml.encode_utf16() {
        utf16.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&tmp_xml, utf16).map_err(|e| format!("write task xml: {e}"))?;

    let out = Command::new(system32("schtasks.exe"))
        .args([
            "/create",
            "/tn",
            AUTOSTART_TASK_NAME,
            "/xml",
            &tmp_xml.to_string_lossy(),
            "/f",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("schtasks create: {e}"))?;
    let _ = std::fs::remove_file(&tmp_xml);

    if out.status.success() {
        Ok(true)
    } else {
        Err(format!(
            "schtasks вернул ошибку: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

pub fn spawn_sibling_exe(exe_name: &str) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let target = me
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(exe_name);
    if !target.is_file() {
        return Err(format!("Не найден {}", target.display()));
    }
    Command::new(&target)
        .current_dir(target.parent().unwrap_or_else(|| Path::new(".")))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Не удалось запустить {exe_name}: {e}"))
}
