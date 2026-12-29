//! User-mode per-application traffic filtering (`AppSplitMode`) over `bin/WinDivert.dll`.
//!
//! Architecture (verified in PoC stop-gate against live `winws.exe` and `winws2.exe`):
//! - Loads `bin/WinDivert.dll` dynamically (`LoadLibraryW` / `GetProcAddress`), so startup
//!   never fails if the driver DLL is absent and no static `.lib` is required.
//! - Uses a **Dual-Priority Gate**:
//!   - `gate_recv` at `priority = +1000` (executes *before* `winws`/`winws2` at `priority = 0`)
//!     with a narrow filter matching only the active engine's `--wf-tcp`/`--wf-udp` ports
//!     (and outbound-only when the engine only intercepts outbound traffic).
//!   - `gate_bypass` at `priority = -1000` with `WINDIVERT_FLAG_SEND_ONLY` (`filter = "false"`).
//!   - Packets that must pass through `winws`/`winws2` are re-injected via `gate_recv (+1000)`,
//!     so `WinDivert64.sys` delivers them to `winws`/`winws2` with `Impostor = 0`.
//!   - Packets that must bypass `winws`/`winws2` are re-injected via `gate_bypass (-1000)`,
//!     so `WinDivert64.sys` (`packet_priority <= priority`) skips `winws`/`winws2` cleanly
//!     with zero TTL decrement and zero impostor hacks.
//! - Tracks `5-tuple -> (pid, is_selected)` and `(proto, local_port) -> (pid, is_selected)` via
//!   initial `GetExtendedTcpTable`/`GetExtendedUdpTable` snapshots + `WINDIVERT_LAYER_SOCKET`
//!   + `WINDIVERT_LAYER_FLOW`, refusing to let kernel-reinjected `PID <= 4` events overwrite
//!   real user process IDs (`PID > 4`).
//! - In `AppSplitMode::All`, no WinDivert handles are opened (zero overhead).

use crate::config::AppSplitMode;
use crate::strategies::{BuiltCommand, EngineKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{c_void, CString};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HMODULE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningAppInfo {
    pub exe_name: String,
    pub full_path: String,
    pub pid_count: usize,
}

/// Enumerates running user-space processes grouped by lowercase executable path.
pub fn list_running_apps() -> Vec<RunningAppInfo> {
    let mut grouped: BTreeMap<String, RunningAppInfo> = BTreeMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return Vec::new();
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if !exe_name.is_empty() {
                        let full_path = get_process_full_path(pid).unwrap_or_default();
                        let key = if !full_path.is_empty() {
                            full_path.to_ascii_lowercase()
                        } else {
                            exe_name.to_ascii_lowercase()
                        };
                        grouped
                            .entry(key)
                            .and_modify(|info| info.pid_count += 1)
                            .or_insert(RunningAppInfo {
                                exe_name,
                                full_path,
                                pid_count: 1,
                            });
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }

    let mut out: Vec<RunningAppInfo> = grouped.into_values().collect();
    out.sort_by(|a, b| {
        a.exe_name
            .to_ascii_lowercase()
            .cmp(&b.exe_name.to_ascii_lowercase())
            .then_with(|| a.full_path.to_ascii_lowercase().cmp(&b.full_path.to_ascii_lowercase()))
    });
    out
}

fn get_process_full_path(pid: u32) -> Option<String> {
    if pid <= 4 {
        return None;
    }
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(h);
        if ok.is_err() || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

// ---------------- WinDivert 2.2 Dynamic FFI ----------------

const WINDIVERT_LAYER_NETWORK: i32 = 0;
const WINDIVERT_LAYER_FLOW: i32 = 2;
const WINDIVERT_LAYER_SOCKET: i32 = 3;

const WINDIVERT_EVENT_FLOW_ESTABLISHED: u8 = 1;
const WINDIVERT_EVENT_FLOW_DELETED: u8 = 2;
const WINDIVERT_EVENT_SOCKET_BIND: u8 = 3;
const WINDIVERT_EVENT_SOCKET_CONNECT: u8 = 4;
const WINDIVERT_EVENT_SOCKET_ACCEPT: u8 = 6;
const WINDIVERT_EVENT_SOCKET_CLOSE: u8 = 7;

const WINDIVERT_FLAG_SNIFF: u64 = 0x0001;
const WINDIVERT_FLAG_RECV_ONLY: u64 = 0x0004;
const WINDIVERT_FLAG_SEND_ONLY: u64 = 0x0008;

const WINDIVERT_SHUTDOWN_BOTH: i32 = 0x3;
const INVALID_HANDLE_VALUE: isize = -1;

const GATE_RECV_PRIORITY: i16 = 1000;
const GATE_BYPASS_PRIORITY: i16 = -1000;

#[repr(C)]
#[derive(Clone, Copy)]
struct WinDivertAddress {
    timestamp: i64,
    flags_u32: u32,
    reserved2: u32,
    data: [u8; 64],
}

impl Default for WinDivertAddress {
    fn default() -> Self {
        Self {
            timestamp: 0,
            flags_u32: 0,
            reserved2: 0,
            data: [0u8; 64],
        }
    }
}

impl WinDivertAddress {
    fn event(&self) -> u8 {
        ((self.flags_u32 >> 8) & 0xFF) as u8
    }
    fn outbound(&self) -> bool {
        ((self.flags_u32 >> 17) & 1) != 0
    }
    fn set_impostor(&mut self, v: bool) {
        if v {
            self.flags_u32 |= 1 << 19;
        } else {
            self.flags_u32 &= !(1 << 19);
        }
    }
    fn ipv6(&self) -> bool {
        ((self.flags_u32 >> 20) & 1) != 0
    }

    fn socket_or_flow_info(&self) -> (u32, [u32; 4], [u32; 4], u16, u16, u8) {
        let pid = u32::from_ne_bytes(self.data[16..20].try_into().unwrap());
        let mut local_addr = [0u32; 4];
        let mut remote_addr = [0u32; 4];
        for i in 0..4 {
            let lo = 20 + i * 4;
            local_addr[i] = u32::from_ne_bytes(self.data[lo..lo + 4].try_into().unwrap());
            let ro = 36 + i * 4;
            remote_addr[i] = u32::from_ne_bytes(self.data[ro..ro + 4].try_into().unwrap());
        }
        let local_port = u16::from_ne_bytes(self.data[52..54].try_into().unwrap());
        let remote_port = u16::from_ne_bytes(self.data[54..56].try_into().unwrap());
        let proto = self.data[56];
        (pid, local_addr, remote_addr, local_port, remote_port, proto)
    }
}

type FnWinDivertOpen = unsafe extern "system" fn(*const i8, i32, i16, u64) -> isize;
type FnWinDivertRecv =
    unsafe extern "system" fn(isize, *mut c_void, u32, *mut u32, *mut WinDivertAddress) -> i32;
type FnWinDivertSend =
    unsafe extern "system" fn(isize, *const c_void, u32, *mut u32, *const WinDivertAddress) -> i32;
type FnWinDivertShutdown = unsafe extern "system" fn(isize, i32) -> i32;
type FnWinDivertClose = unsafe extern "system" fn(isize) -> i32;

struct WinDivertApi {
    _module: HMODULE,
    open: FnWinDivertOpen,
    recv: FnWinDivertRecv,
    send: FnWinDivertSend,
    shutdown: FnWinDivertShutdown,
    close: FnWinDivertClose,
}

unsafe impl Send for WinDivertApi {}
unsafe impl Sync for WinDivertApi {}

impl WinDivertApi {
    fn load(dll_path: &Path) -> Result<Self, String> {
        if !dll_path.is_file() {
            return Err(format!("Не найден {}", dll_path.display()));
        }
        let wide: Vec<u16> = dll_path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let module = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
            .map_err(|e| format!("LoadLibraryW({}): {e}", dll_path.display()))?;

        macro_rules! load_sym {
            ($name:literal, $ty:ty) => {{
                let c = CString::new($name).unwrap();
                let p = unsafe { GetProcAddress(module, PCSTR(c.as_ptr() as *const u8)) }
                    .ok_or_else(|| format!("GetProcAddress({}) не найден", $name))?;
                unsafe { std::mem::transmute::<_, $ty>(p) }
            }};
        }

        Ok(Self {
            _module: module,
            open: load_sym!("WinDivertOpen", FnWinDivertOpen),
            recv: load_sym!("WinDivertRecv", FnWinDivertRecv),
            send: load_sym!("WinDivertSend", FnWinDivertSend),
            shutdown: load_sym!("WinDivertShutdown", FnWinDivertShutdown),
            close: load_sym!("WinDivertClose", FnWinDivertClose),
        })
    }

    fn open_handle(&self, filter: &str, layer: i32, priority: i16, flags: u64) -> Result<isize, u32> {
        let c = CString::new(filter).map_err(|_| 87u32)?;
        let h = unsafe { (self.open)(c.as_ptr(), layer, priority, flags) };
        if h == INVALID_HANDLE_VALUE || h == 0 {
            Err(unsafe { GetLastError().0 })
        } else {
            Ok(h)
        }
    }

    fn shutdown_and_close(&self, h: isize) {
        if h != 0 && h != INVALID_HANDLE_VALUE {
            unsafe {
                let _ = (self.shutdown)(h, WINDIVERT_SHUTDOWN_BOTH);
                let _ = (self.close)(h);
            }
        }
    }
}

// ---------------- IPHelper Dynamic FFI ----------------

type FnGetExtendedTcpTable =
    unsafe extern "system" fn(*mut c_void, *mut u32, i32, u32, u32, u32) -> u32;
type FnGetExtendedUdpTable =
    unsafe extern "system" fn(*mut c_void, *mut u32, i32, u32, u32, u32) -> u32;

const AF_INET: u32 = 2;
const AF_INET6: u32 = 23;
const TCP_TABLE_OWNER_PID_ALL: u32 = 5;
const UDP_TABLE_OWNER_PID: u32 = 1;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

#[repr(C)]
struct MibTcpRowOwnerPid {
    state: u32,
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
    owning_pid: u32,
}

#[repr(C)]
struct MibTcp6RowOwnerPid {
    local_addr: [u8; 16],
    local_scope_id: u32,
    local_port: u32,
    remote_addr: [u8; 16],
    remote_scope_id: u32,
    remote_port: u32,
    state: u32,
    owning_pid: u32,
}

#[repr(C)]
struct MibUdpRowOwnerPid {
    local_addr: u32,
    local_port: u32,
    owning_pid: u32,
}

#[repr(C)]
struct MibUdp6RowOwnerPid {
    local_addr: [u8; 16],
    local_scope_id: u32,
    local_port: u32,
    owning_pid: u32,
}

fn ntohs_u32(port_field: u32) -> u16 {
    u16::from_be((port_field & 0xFFFF) as u16)
}

fn query_table(mut f: impl FnMut(*mut c_void, *mut u32) -> u32) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let r = f(std::ptr::null_mut(), &mut size);
    if r != ERROR_INSUFFICIENT_BUFFER && r != 0 {
        return None;
    }
    let mut buf = vec![0u8; (size as usize).saturating_add(4096)];
    let mut cap = buf.len() as u32;
    if f(buf.as_mut_ptr() as *mut c_void, &mut cap) == 0 {
        buf.truncate(cap as usize);
        Some(buf)
    } else {
        None
    }
}

// ---------------- App Selection & Socket Table ----------------

#[derive(Debug, Clone)]
pub struct SelectedApps {
    by_exe_name: HashSet<String>,
    by_full_path: HashSet<String>,
}

impl SelectedApps {
    pub fn from_list(items: &[String]) -> Self {
        let mut by_exe_name = HashSet::new();
        let mut by_full_path = HashSet::new();
        for raw in items {
            let clean = raw.trim().replace('/', "\\").to_ascii_lowercase();
            if clean.is_empty() {
                continue;
            }
            if clean.contains('\\') {
                by_full_path.insert(clean);
            } else {
                by_exe_name.insert(clean);
            }
        }
        Self {
            by_exe_name,
            by_full_path,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.by_exe_name.is_empty() && self.by_full_path.is_empty()
    }

    pub fn matches(&self, full_path: &str) -> bool {
        let lower = full_path.replace('/', "\\").to_ascii_lowercase();
        if self.by_full_path.contains(&lower) {
            return true;
        }
        if let Some(name) = Path::new(&lower).file_name().and_then(|n| n.to_str()) {
            if self.by_exe_name.contains(name) {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FiveTuple {
    proto: u8,
    local_ip: IpAddr,
    local_port: u16,
    remote_ip: IpAddr,
    remote_port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct LocalSock {
    proto: u8,
    local_port: u16,
}

#[derive(Clone, Copy)]
struct SockEntry {
    pid: u32,
    selected: bool,
    touched: Instant,
}

const MAX_TABLE_ENTRIES: usize = 8192;
const ENTRY_TTL: Duration = Duration::from_secs(300);

struct SocketTable {
    selected: SelectedApps,
    by_tuple: HashMap<FiveTuple, SockEntry>,
    by_local: HashMap<LocalSock, SockEntry>,
    pid_cache: HashMap<u32, (bool, Instant)>,
}

struct IpHelperApi {
    get_tcp: FnGetExtendedTcpTable,
    get_udp: FnGetExtendedUdpTable,
}

fn iphelper_api() -> Result<&'static IpHelperApi, String> {
    static API: OnceLock<Result<IpHelperApi, String>> = OnceLock::new();
    API.get_or_init(|| {
        let wide: Vec<u16> = "iphlpapi.dll\0".encode_utf16().collect();
        let m = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
            .map_err(|e| format!("LoadLibraryW(iphlpapi.dll): {e}"))?;
        let get_tcp: FnGetExtendedTcpTable = unsafe {
            let c = CString::new("GetExtendedTcpTable").unwrap();
            let p = GetProcAddress(m, PCSTR(c.as_ptr() as *const u8))
                .ok_or_else(|| "GetExtendedTcpTable missing".to_string())?;
            std::mem::transmute(p)
        };
        let get_udp: FnGetExtendedUdpTable = unsafe {
            let c = CString::new("GetExtendedUdpTable").unwrap();
            let p = GetProcAddress(m, PCSTR(c.as_ptr() as *const u8))
                .ok_or_else(|| "GetExtendedUdpTable missing".to_string())?;
            std::mem::transmute(p)
        };
        Ok(IpHelperApi { get_tcp, get_udp })
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn cached_or_resolve_pid_selected(table: &RwLock<SocketTable>, pid: u32) -> bool {
    if pid <= 4 {
        return false;
    }
    let now = Instant::now();
    if let Ok(g) = table.read() {
        if let Some(&(sel, ts)) = g.pid_cache.get(&pid) {
            if now.duration_since(ts) < Duration::from_secs(60) {
                return sel;
            }
        }
    }
    let path = get_process_full_path(pid);
    if let Ok(mut g) = table.write() {
        let sel = path
            .as_deref()
            .map(|p| g.selected.matches(p))
            .unwrap_or(false);
        if g.pid_cache.len() > 1024 {
            g.pid_cache
                .retain(|_, (_, ts)| now.duration_since(*ts) < Duration::from_secs(60));
        }
        g.pid_cache.insert(pid, (sel, now));
        return sel;
    }
    false
}

impl SocketTable {
    fn new(selected: SelectedApps) -> Self {
        Self {
            selected,
            by_tuple: HashMap::with_capacity(512),
            by_local: HashMap::with_capacity(512),
            pid_cache: HashMap::with_capacity(256),
        }
    }

    fn is_pid_selected(&mut self, pid: u32) -> bool {
        if pid <= 4 {
            return false;
        }
        let now = Instant::now();
        if let Some(&(sel, ts)) = self.pid_cache.get(&pid) {
            if now.duration_since(ts) < Duration::from_secs(60) {
                return sel;
            }
        }
        let sel = get_process_full_path(pid)
            .map(|p| self.selected.matches(&p))
            .unwrap_or(false);
        if self.pid_cache.len() > 1024 {
            self.pid_cache
                .retain(|_, (_, ts)| now.duration_since(*ts) < Duration::from_secs(60));
        }
        self.pid_cache.insert(pid, (sel, now));
        sel
    }

    fn upsert_with_selected(
        &mut self,
        tuple: Option<FiveTuple>,
        proto: u8,
        lport: u16,
        pid: u32,
        selected: bool,
    ) {
        let now = Instant::now();
        // Never allow kernel-reinjected flow events (PID 0/4) to overwrite a real user PID (>4).
        if pid <= 4 {
            if lport != 0 && self.by_local.contains_key(&LocalSock { proto, local_port: lport }) {
                return;
            }
            if let Some(t) = tuple {
                if self.by_tuple.contains_key(&t) {
                    return;
                }
            }
        }

        let entry = SockEntry {
            pid,
            selected,
            touched: now,
        };

        if lport != 0 {
            let key = LocalSock {
                proto,
                local_port: lport,
            };
            let allow = match self.by_local.get(&key) {
                Some(existing) if existing.pid > 4 && pid <= 4 => false,
                _ => true,
            };
            if allow {
                self.by_local.insert(key, entry);
            }
        }
        if let Some(t) = tuple {
            let allow = match self.by_tuple.get(&t) {
                Some(existing) if existing.pid > 4 && pid <= 4 => false,
                _ => true,
            };
            if allow {
                self.by_tuple.insert(t, entry);
            }
        }

        if self.by_tuple.len() > MAX_TABLE_ENTRIES {
            self.by_tuple
                .retain(|_, v| now.duration_since(v.touched) < ENTRY_TTL);
        }
        if self.by_local.len() > MAX_TABLE_ENTRIES {
            self.by_local
                .retain(|_, v| now.duration_since(v.touched) < ENTRY_TTL);
        }
    }

    fn upsert(&mut self, tuple: Option<FiveTuple>, proto: u8, lport: u16, pid: u32) {
        let selected = if pid <= 4 {
            false
        } else {
            self.is_pid_selected(pid)
        };
        self.upsert_with_selected(tuple, proto, lport, pid, selected);
    }

    fn remove(&mut self, tuple: Option<FiveTuple>, pid: u32) {
        if pid <= 4 {
            return;
        }
        if let Some(t) = tuple {
            self.by_tuple.remove(&t);
        }
        // Keep pid_cache TTL-based so closing one socket of a multi-socket app does not
        // force repeated OpenProcess + QueryFullProcessImageNameW syscalls.
    }

    fn prune_stale(&mut self, now: Instant) {
        self.by_tuple
            .retain(|_, v| now.duration_since(v.touched) < ENTRY_TTL);
        self.by_local
            .retain(|_, v| now.duration_since(v.touched) < ENTRY_TTL);
        self.pid_cache
            .retain(|_, (_, ts)| now.duration_since(*ts) < Duration::from_secs(60));
    }

    fn lookup_selected(&self, tuple: &FiveTuple) -> Option<bool> {
        if let Some(e) = self.by_tuple.get(tuple) {
            return Some(e.selected);
        }
        self.by_local
            .get(&LocalSock {
                proto: tuple.proto,
                local_port: tuple.local_port,
            })
            .map(|e| e.selected)
    }

    fn seed_from_iphelper(&mut self) -> Result<(usize, usize), String> {
        let api = iphelper_api()?;
        let get_tcp = api.get_tcp;
        let get_udp = api.get_udp;

        let mut tcp_count = 0usize;
        let mut udp_count = 0usize;

        if let Some(buf) = query_table(|p, sz| unsafe {
            get_tcp(p, sz, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0)
        }) {
            if buf.len() >= 4 {
                let n = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
                let row_sz = std::mem::size_of::<MibTcpRowOwnerPid>();
                for i in 0..n {
                    let off = 4 + i * row_sz;
                    if off + row_sz > buf.len() {
                        break;
                    }
                    let row = unsafe { &*(buf.as_ptr().add(off) as *const MibTcpRowOwnerPid) };
                    let lp = ntohs_u32(row.local_port);
                    let rp = ntohs_u32(row.remote_port);
                    let tuple = (rp != 0).then(|| FiveTuple {
                        proto: 6,
                        local_ip: IpAddr::V4(Ipv4Addr::from(row.local_addr.to_ne_bytes())),
                        local_port: lp,
                        remote_ip: IpAddr::V4(Ipv4Addr::from(row.remote_addr.to_ne_bytes())),
                        remote_port: rp,
                    });
                    self.upsert(tuple, 6, lp, row.owning_pid);
                    tcp_count += 1;
                }
            }
        }

        if let Some(buf) = query_table(|p, sz| unsafe {
            get_tcp(p, sz, 0, AF_INET6, TCP_TABLE_OWNER_PID_ALL, 0)
        }) {
            if buf.len() >= 4 {
                let n = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
                let row_sz = std::mem::size_of::<MibTcp6RowOwnerPid>();
                for i in 0..n {
                    let off = 4 + i * row_sz;
                    if off + row_sz > buf.len() {
                        break;
                    }
                    let row = unsafe { &*(buf.as_ptr().add(off) as *const MibTcp6RowOwnerPid) };
                    let lp = ntohs_u32(row.local_port);
                    let rp = ntohs_u32(row.remote_port);
                    let tuple = (rp != 0).then(|| FiveTuple {
                        proto: 6,
                        local_ip: IpAddr::V6(Ipv6Addr::from(row.local_addr)),
                        local_port: lp,
                        remote_ip: IpAddr::V6(Ipv6Addr::from(row.remote_addr)),
                        remote_port: rp,
                    });
                    self.upsert(tuple, 6, lp, row.owning_pid);
                    tcp_count += 1;
                }
            }
        }

        if let Some(buf) = query_table(|p, sz| unsafe {
            get_udp(p, sz, 0, AF_INET, UDP_TABLE_OWNER_PID, 0)
        }) {
            if buf.len() >= 4 {
                let n = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
                let row_sz = std::mem::size_of::<MibUdpRowOwnerPid>();
                for i in 0..n {
                    let off = 4 + i * row_sz;
                    if off + row_sz > buf.len() {
                        break;
                    }
                    let row = unsafe { &*(buf.as_ptr().add(off) as *const MibUdpRowOwnerPid) };
                    let lp = ntohs_u32(row.local_port);
                    self.upsert(None, 17, lp, row.owning_pid);
                    udp_count += 1;
                }
            }
        }

        if let Some(buf) = query_table(|p, sz| unsafe {
            get_udp(p, sz, 0, AF_INET6, UDP_TABLE_OWNER_PID, 0)
        }) {
            if buf.len() >= 4 {
                let n = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
                let row_sz = std::mem::size_of::<MibUdp6RowOwnerPid>();
                for i in 0..n {
                    let off = 4 + i * row_sz;
                    if off + row_sz > buf.len() {
                        break;
                    }
                    let row = unsafe { &*(buf.as_ptr().add(off) as *const MibUdp6RowOwnerPid) };
                    let lp = ntohs_u32(row.local_port);
                    self.upsert(None, 17, lp, row.owning_pid);
                    udp_count += 1;
                }
            }
        }

        Ok((tcp_count, udp_count))
    }
}

fn windivert_ip_to_std(raw: [u32; 4], ipv6: bool) -> IpAddr {
    if !ipv6 {
        IpAddr::V4(Ipv4Addr::from(raw[0]))
    } else {
        let mut bytes = [0u8; 16];
        for i in 0..4 {
            let b = raw[3 - i].to_be_bytes();
            bytes[i * 4..(i + 1) * 4].copy_from_slice(&b);
        }
        IpAddr::V6(Ipv6Addr::from(bytes))
    }
}

fn parse_packet_tuple(pkt: &[u8], outbound: bool) -> Option<FiveTuple> {
    if pkt.is_empty() {
        return None;
    }
    let version = pkt[0] >> 4;
    let (proto, src_ip, dst_ip, l4_off) = if version == 4 {
        if pkt.len() < 20 {
            return None;
        }
        let ihl = ((pkt[0] & 0x0F) as usize) * 4;
        if pkt.len() < ihl + 4 {
            return None;
        }
        let proto = pkt[9];
        let src = IpAddr::V4(Ipv4Addr::new(pkt[12], pkt[13], pkt[14], pkt[15]));
        let dst = IpAddr::V4(Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]));
        (proto, src, dst, ihl)
    } else if version == 6 {
        if pkt.len() < 44 {
            return None;
        }
        let proto = pkt[6];
        let mut s = [0u8; 16];
        let mut d = [0u8; 16];
        s.copy_from_slice(&pkt[8..24]);
        d.copy_from_slice(&pkt[24..40]);
        (
            proto,
            IpAddr::V6(Ipv6Addr::from(s)),
            IpAddr::V6(Ipv6Addr::from(d)),
            40,
        )
    } else {
        return None;
    };

    if proto != 6 && proto != 17 {
        return None;
    }
    let src_port = u16::from_be_bytes([pkt[l4_off], pkt[l4_off + 1]]);
    let dst_port = u16::from_be_bytes([pkt[l4_off + 2], pkt[l4_off + 3]]);

    if outbound {
        Some(FiveTuple {
            proto,
            local_ip: src_ip,
            local_port: src_port,
            remote_ip: dst_ip,
            remote_port: dst_port,
        })
    } else {
        Some(FiveTuple {
            proto,
            local_ip: dst_ip,
            local_port: dst_port,
            remote_ip: src_ip,
            remote_port: src_port,
        })
    }
}

// ---------------- Narrow WinDivert Filter Derivation ----------------

fn port_spec_to_expr(field: &str, specs: &[String]) -> Option<String> {
    let mut clauses = Vec::new();
    for spec in specs {
        for part in spec.split(',') {
            let p = part.trim();
            if p.is_empty() || p.starts_with('~') {
                continue;
            }
            if let Some((a, b)) = p.split_once('-') {
                if let (Ok(lo), Ok(hi)) = (a.parse::<u16>(), b.parse::<u16>()) {
                    if lo == hi {
                        clauses.push(format!("{field} == {lo}"));
                    } else if lo < hi {
                        clauses.push(format!("({field} >= {lo} and {field} <= {hi})"));
                    }
                }
            } else if let Ok(port) = p.parse::<u16>() {
                clauses.push(format!("{field} == {port}"));
            }
        }
    }
    if clauses.is_empty() {
        None
    } else {
        Some(format!("({})", clauses.join(" or ")))
    }
}

/// Derives a tight WinDivert network filter matching only the ports & directions that
/// the active `winws` / `winws2` command intercepts. Keeps unrelated traffic (LAN, SMB,
/// inbound downloads on outbound-only `winws2` profiles) completely in kernel.
pub fn build_gate_filter(cmd: &BuiltCommand) -> String {
    let mut tcp_out = Vec::new();
    let mut tcp_in = Vec::new();
    let mut udp_out = Vec::new();
    let mut udp_in = Vec::new();

    for arg in &cmd.args {
        if let Some(v) = arg.strip_prefix("--wf-tcp=") {
            tcp_out.push(v.to_string());
            if cmd.engine == EngineKind::Winws {
                tcp_in.push(v.to_string());
            }
        } else if let Some(v) = arg.strip_prefix("--wf-tcp-out=") {
            tcp_out.push(v.to_string());
        } else if let Some(v) = arg.strip_prefix("--wf-tcp-in=") {
            tcp_in.push(v.to_string());
        } else if let Some(v) = arg.strip_prefix("--wf-udp=") {
            udp_out.push(v.to_string());
        } else if let Some(v) = arg.strip_prefix("--wf-udp-out=") {
            udp_out.push(v.to_string());
        } else if let Some(v) = arg.strip_prefix("--wf-udp-in=") {
            udp_in.push(v.to_string());
        }
    }

    let mut dir_clauses = Vec::new();

    let mut out_proto = Vec::new();
    if let Some(e) = port_spec_to_expr("tcp.DstPort", &tcp_out) {
        out_proto.push(format!("(tcp and {e})"));
    }
    if let Some(e) = port_spec_to_expr("udp.DstPort", &udp_out) {
        out_proto.push(format!("(udp and {e})"));
    }
    if !out_proto.is_empty() {
        dir_clauses.push(format!("(outbound and ({}))", out_proto.join(" or ")));
    }

    let mut in_proto = Vec::new();
    if let Some(e) = port_spec_to_expr("tcp.SrcPort", &tcp_in) {
        if cmd.engine == EngineKind::Winws {
            // winws v1 only inspects inbound SYN-ACK / RST / FIN for conntrack/autohostlist.
            in_proto.push(format!(
                "(tcp and ((tcp.Ack and tcp.Syn) or tcp.Rst or tcp.Fin) and {e})"
            ));
        } else {
            in_proto.push(format!("(tcp and {e})"));
        }
    }
    if let Some(e) = port_spec_to_expr("udp.SrcPort", &udp_in) {
        in_proto.push(format!("(udp and {e})"));
    }
    if !in_proto.is_empty() {
        dir_clauses.push(format!("(inbound and ({}))", in_proto.join(" or ")));
    }

    if dir_clauses.is_empty() {
        return "!impostor and !loopback and outbound and (tcp or udp)".to_string();
    }

    format!("!impostor and !loopback and ({})", dir_clauses.join(" or "))
}

// ---------------- Controller Lifecycle ----------------

struct ActiveGate {
    api: Arc<WinDivertApi>,
    stop: Arc<AtomicBool>,
    handles: Vec<isize>,
    threads: Vec<JoinHandle<()>>,
}

impl ActiveGate {
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for &h in &self.handles {
            self.api.shutdown_and_close(h);
        }
        self.handles.clear();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for ActiveGate {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct AppSplitController {
    active: Option<ActiveGate>,
    status_text: String,
    mode: AppSplitMode,
    apps_count: usize,
}

impl Default for AppSplitController {
    fn default() -> Self {
        Self {
            active: None,
            status_text: crate::i18n::tr("Выкл (все программы)", "Off (all apps)").to_string(),
            mode: AppSplitMode::All,
            apps_count: 0,
        }
    }
}

impl AppSplitController {
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn status(&self) -> (bool, String) {
        let active = self.active.is_some();
        let text = Self::format_status(active, self.mode, self.apps_count);
        (active, text)
    }

    fn format_status(active: bool, mode: AppSplitMode, apps_count: usize) -> String {
        let en = crate::i18n::is_en();
        if !active {
            return match mode {
                AppSplitMode::All => crate::i18n::tr("Выкл (все программы)", "Off (all apps)").to_string(),
                AppSplitMode::ExcludeSelected if apps_count == 0 => crate::i18n::tr(
                    "Кроме выбранных (список пуст — фильтр не требуется)",
                    "Exclude selected (empty list — no filter needed)",
                )
                .to_string(),
                AppSplitMode::OnlySelected if apps_count == 0 => crate::i18n::tr(
                    "Только выбранные (список пуст — трафик идёт напрямую)",
                    "Only selected (empty list — traffic goes direct)",
                )
                .to_string(),
                AppSplitMode::ExcludeSelected => crate::i18n::tr(
                    "Остановлен (кроме выбранных)",
                    "Stopped (exclude selected)",
                )
                .to_string(),
                AppSplitMode::OnlySelected => crate::i18n::tr(
                    "Остановлен (только выбранные)",
                    "Stopped (only selected)",
                )
                .to_string(),
            };
        }
        match mode {
            AppSplitMode::ExcludeSelected => {
                if en {
                    format!("Active: exclude selected ({apps_count} apps)")
                } else {
                    format!("Активен: кроме выбранных ({apps_count} прогр.)")
                }
            }
            AppSplitMode::OnlySelected => {
                if apps_count == 0 {
                    crate::i18n::tr(
                        "Активен: только выбранные (0 прогр. — весь трафик мимо)",
                        "Active: only selected (0 apps — all traffic bypassed)",
                    )
                    .to_string()
                } else if en {
                    format!("Active: only selected ({apps_count} apps)")
                } else {
                    format!("Активен: только выбранные ({apps_count} прогр.)")
                }
            }
            AppSplitMode::All => {
                crate::i18n::tr("Выкл (все программы)", "Off (all apps)").to_string()
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut g) = self.active.take() {
            g.shutdown();
        }
        self.status_text = Self::format_status(false, self.mode, self.apps_count);
    }

    pub fn start(
        &mut self,
        root: &Path,
        mode: AppSplitMode,
        apps: &[String],
        built_cmd: &BuiltCommand,
    ) -> Result<(), String> {
        self.stop();
        self.mode = mode;
        self.apps_count = apps.len();

        if mode == AppSplitMode::All {
            self.status_text = Self::format_status(false, mode, 0);
            return Ok(());
        }

        let selected = SelectedApps::from_list(apps);
        if (mode == AppSplitMode::ExcludeSelected || mode == AppSplitMode::OnlySelected)
            && selected.is_empty()
        {
            self.apps_count = 0;
            self.status_text = Self::format_status(false, mode, 0);
            return Ok(());
        }

        let dll_path = root.join("bin").join("WinDivert.dll");
        let api = Arc::new(WinDivertApi::load(&dll_path)?);

        let table = Arc::new(RwLock::new(SocketTable::new(selected)));
        if let Ok(mut g) = table.write() {
            let _ = g.seed_from_iphelper();
        }

        let h_sock = api
            .open_handle(
                "event == CONNECT or event == BIND or event == ACCEPT or event == CLOSE",
                WINDIVERT_LAYER_SOCKET,
                0,
                WINDIVERT_FLAG_SNIFF | WINDIVERT_FLAG_RECV_ONLY,
            )
            .map_err(|e| format!("AppSplit WinDivertOpen(SOCKET): код {e}"))?;

        let h_flow = match api.open_handle(
            "!loopback and (tcp or udp)",
            WINDIVERT_LAYER_FLOW,
            0,
            WINDIVERT_FLAG_SNIFF | WINDIVERT_FLAG_RECV_ONLY,
        ) {
            Ok(h) => h,
            Err(e) => {
                api.shutdown_and_close(h_sock);
                return Err(format!("AppSplit WinDivertOpen(FLOW): код {e}"));
            }
        };

        let net_filter = build_gate_filter(built_cmd);
        let h_gate_recv = match api.open_handle(
            &net_filter,
            WINDIVERT_LAYER_NETWORK,
            GATE_RECV_PRIORITY,
            0,
        ) {
            Ok(h) => h,
            Err(e) => {
                api.shutdown_and_close(h_flow);
                api.shutdown_and_close(h_sock);
                return Err(format!("AppSplit WinDivertOpen(NETWORK +1000): код {e}"));
            }
        };

        let h_gate_bypass = match api.open_handle(
            "false",
            WINDIVERT_LAYER_NETWORK,
            GATE_BYPASS_PRIORITY,
            WINDIVERT_FLAG_SEND_ONLY,
        ) {
            Ok(h) => h,
            Err(e) => {
                api.shutdown_and_close(h_gate_recv);
                api.shutdown_and_close(h_flow);
                api.shutdown_and_close(h_sock);
                return Err(format!("AppSplit WinDivertOpen(SEND_ONLY -1000): код {e}"));
            }
        };

        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::with_capacity(3);

        for (idx, handle) in [h_sock, h_flow].into_iter().enumerate() {
            let api_c = Arc::clone(&api);
            let tab_c = Arc::clone(&table);
            let stop_c = Arc::clone(&stop);
            let th_name = if idx == 0 {
                "app-split-sock"
            } else {
                "app-split-flow"
            };
            let handle_th = std::thread::Builder::new()
                .name(th_name.to_string())
                .spawn(move || {
                    let mut addr = WinDivertAddress::default();
                    let mut last_prune = Instant::now();
                    while !stop_c.load(Ordering::Relaxed) {
                        let mut rlen = 0u32;
                        let ok = unsafe {
                            (api_c.recv)(handle, std::ptr::null_mut(), 0, &mut rlen, &mut addr)
                        };
                        if ok == 0 {
                            break;
                        }
                        let ev = addr.event();
                        let ipv6 = addr.ipv6();
                        let (pid, lraw, rraw, lport, rport, proto) = addr.socket_or_flow_info();
                        if proto != 6 && proto != 17 {
                            continue;
                        }
                        let tuple = (rport != 0).then(|| FiveTuple {
                            proto,
                            local_ip: windivert_ip_to_std(lraw, ipv6),
                            local_port: lport,
                            remote_ip: windivert_ip_to_std(rraw, ipv6),
                            remote_port: rport,
                        });
                        match ev {
                            WINDIVERT_EVENT_SOCKET_BIND
                            | WINDIVERT_EVENT_SOCKET_CONNECT
                            | WINDIVERT_EVENT_SOCKET_ACCEPT
                            | WINDIVERT_EVENT_FLOW_ESTABLISHED => {
                                // Resolve PID path outside the write lock to avoid blocking packet forwarding.
                                let selected = cached_or_resolve_pid_selected(&tab_c, pid);
                                if let Ok(mut g) = tab_c.write() {
                                    g.upsert_with_selected(tuple, proto, lport, pid, selected);
                                    if last_prune.elapsed() >= Duration::from_secs(60) {
                                        last_prune = Instant::now();
                                        g.prune_stale(last_prune);
                                    }
                                }
                            }
                            WINDIVERT_EVENT_SOCKET_CLOSE | WINDIVERT_EVENT_FLOW_DELETED => {
                                if let Ok(mut g) = tab_c.write() {
                                    g.remove(tuple, pid);
                                }
                            }
                            _ => {}
                        }
                    }
                })
                .map_err(|e| format!("AppSplit spawn({th_name}): {e}"))?;
            threads.push(handle_th);
        }

        // Network routing thread
        {
            let api_c = Arc::clone(&api);
            let tab_c = Arc::clone(&table);
            let stop_c = Arc::clone(&stop);
            let gate_th = std::thread::Builder::new()
                .name("app-split-gate".to_string())
                .spawn(move || {
                let mut buf = vec![0u8; 65535];
                let mut addr = WinDivertAddress::default();
                while !stop_c.load(Ordering::Relaxed) {
                    let mut rlen = 0u32;
                    let ok = unsafe {
                        (api_c.recv)(
                            h_gate_recv,
                            buf.as_mut_ptr() as *mut c_void,
                            buf.len() as u32,
                            &mut rlen,
                            &mut addr,
                        )
                    };
                    if ok == 0 {
                        break;
                    }
                    let pkt = &buf[..rlen as usize];
                    let is_selected = parse_packet_tuple(pkt, addr.outbound())
                        .and_then(|t| tab_c.read().ok().and_then(|g| g.lookup_selected(&t)))
                        .unwrap_or(false);

                    let should_bypass_winws = match mode {
                        AppSplitMode::ExcludeSelected => is_selected,
                        AppSplitMode::OnlySelected => !is_selected,
                        AppSplitMode::All => false,
                    };

                    let dst = if should_bypass_winws {
                        h_gate_bypass
                    } else {
                        h_gate_recv
                    };
                    addr.set_impostor(false);
                    let mut slen = 0u32;
                    unsafe {
                        let _ = (api_c.send)(
                            dst,
                            pkt.as_ptr() as *const c_void,
                            rlen,
                            &mut slen,
                            &addr,
                        );
                    }
                }
            })
            .map_err(|e| format!("AppSplit spawn(app-split-gate): {e}"))?;
            threads.push(gate_th);
        }

        self.active = Some(ActiveGate {
            api,
            stop,
            handles: vec![h_gate_recv, h_gate_bypass, h_sock, h_flow],
            threads,
        });
        self.status_text = Self::format_status(true, mode, apps.len());
        Ok(())
    }
}

impl Drop for AppSplitController {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn selected_apps_matches_exe_name_and_full_path_case_insensitively() {
        let sel = SelectedApps::from_list(&[
            "Spotify.exe".into(),
            r"C:\Program Files\Custom\App.exe".into(),
        ]);
        assert!(sel.matches(r"C:\Users\nikko\AppData\Roaming\Spotify\Spotify.exe"));
        assert!(sel.matches(r"c:\program files\custom\app.exe"));
        assert!(!sel.matches(r"C:\Other\App.exe"));
        assert!(!sel.matches(r"C:\Windows\System32\curl.exe"));
    }

    #[test]
    fn build_gate_filter_derives_outbound_only_for_winws2_and_includes_in_for_winws() {
        let w2 = BuiltCommand {
            exe: PathBuf::from("winws2.exe"),
            cwd: PathBuf::from("bin"),
            engine: EngineKind::Winws2,
            args: vec![
                "--wf-tcp-out=80,443".into(),
                "--wf-udp-out=443,19294-19344".into(),
            ],
        };
        let f2 = build_gate_filter(&w2);
        assert!(f2.starts_with("!impostor and !loopback and "));
        assert!(f2.contains("outbound"));
        assert!(!f2.contains("inbound"));
        assert!(f2.contains("tcp.DstPort == 443"));
        assert!(f2.contains("(udp.DstPort >= 19294 and udp.DstPort <= 19344)"));

        let w1 = BuiltCommand {
            exe: PathBuf::from("winws.exe"),
            cwd: PathBuf::from("bin"),
            engine: EngineKind::Winws,
            args: vec!["--wf-tcp=80,443".into(), "--wf-udp=443".into()],
        };
        let f1 = build_gate_filter(&w1);
        assert!(f1.contains("outbound"));
        assert!(f1.contains("inbound"));
        assert!(f1.contains("tcp.Ack and tcp.Syn"));
    }

    #[test]
    fn list_running_apps_returns_real_processes() {
        let apps = list_running_apps();
        assert!(!apps.is_empty(), "Expected at least one running process");
        assert!(apps.iter().all(|a| !a.exe_name.is_empty() && a.pid_count >= 1));
    }
}
