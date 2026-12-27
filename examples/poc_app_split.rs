//! Isolated Phase 3 Stop-Gate PoC (plan section 3.1) for user-mode per-app split tunneling
//! over `bin/WinDivert.dll` + `bin/WinDivert64.sys`.
//!
//! Usage:
//!   cargo run --example poc_app_split -- --probe-tables
//!   cargo run --example poc_app_split -- --self-test            (requires Administrator)
//!   cargo run --example poc_app_split -- --live-engine winws2 --exclude curl.exe  (Admin)

use std::collections::HashMap;
use std::ffi::{c_void, CString};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use windows::core::{PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

// ---------------- WinDivert 2.2 ABI (exact layout from include/windivert.h) ----------------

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
    fn impostor(&self) -> bool {
        ((self.flags_u32 >> 19) & 1) != 0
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

    /// Reads `WINDIVERT_DATA_SOCKET` / `WINDIVERT_DATA_FLOW` fields (identical prefix layout).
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
                    .ok_or_else(|| format!("GetProcAddress({}) failed", $name))?;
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
        let c = CString::new(filter).unwrap();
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

// ---------------- IPHelper FFI (dynamic iphlpapi.dll, no Cargo.toml change) ----------------

type FnGetExtendedTcpTable = unsafe extern "system" fn(*mut c_void, *mut u32, i32, u32, u32, u32) -> u32;
type FnGetExtendedUdpTable = unsafe extern "system" fn(*mut c_void, *mut u32, i32, u32, u32, u32) -> u32;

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

#[derive(Default)]
struct SocketTable {
    by_tuple: HashMap<FiveTuple, (u32, String)>,
    by_local: HashMap<LocalSock, (u32, String)>,
    pid_exe: HashMap<u32, String>,
}

impl SocketTable {
    fn resolve_exe(&mut self, pid: u32) -> String {
        if let Some(name) = self.pid_exe.get(&pid) {
            return name.clone();
        }
        let name = get_exe_name(pid).unwrap_or_else(|| format!("pid:{pid}"));
        self.pid_exe.insert(pid, name.clone());
        name
    }

    fn seed_from_iphelper(&mut self) -> Result<(usize, usize), String> {
        let wide: Vec<u16> = "iphlpapi.dll\0".encode_utf16().collect();
        let m = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
            .map_err(|e| format!("LoadLibraryW(iphlpapi.dll): {e}"))?;
        let get_tcp: FnGetExtendedTcpTable = unsafe {
            let c = CString::new("GetExtendedTcpTable").unwrap();
            let p = GetProcAddress(m, PCSTR(c.as_ptr() as *const u8))
                .ok_or("GetExtendedTcpTable missing")?;
            std::mem::transmute(p)
        };
        let get_udp: FnGetExtendedUdpTable = unsafe {
            let c = CString::new("GetExtendedUdpTable").unwrap();
            let p = GetProcAddress(m, PCSTR(c.as_ptr() as *const u8))
                .ok_or("GetExtendedUdpTable missing")?;
            std::mem::transmute(p)
        };

        let mut tcp_count = 0usize;
        let mut udp_count = 0usize;

        // TCP IPv4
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
                    let exe = self.resolve_exe(row.owning_pid);
                    self.by_local.insert(LocalSock { proto: 6, local_port: lp }, (row.owning_pid, exe.clone()));
                    if rp != 0 {
                        let lip = IpAddr::V4(Ipv4Addr::from(row.local_addr.to_ne_bytes()));
                        let rip = IpAddr::V4(Ipv4Addr::from(row.remote_addr.to_ne_bytes()));
                        self.by_tuple.insert(
                            FiveTuple { proto: 6, local_ip: lip, local_port: lp, remote_ip: rip, remote_port: rp },
                            (row.owning_pid, exe),
                        );
                    }
                    tcp_count += 1;
                }
            }
        }

        // TCP IPv6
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
                    let exe = self.resolve_exe(row.owning_pid);
                    self.by_local.insert(LocalSock { proto: 6, local_port: lp }, (row.owning_pid, exe.clone()));
                    if rp != 0 {
                        let lip = IpAddr::V6(Ipv6Addr::from(row.local_addr));
                        let rip = IpAddr::V6(Ipv6Addr::from(row.remote_addr));
                        self.by_tuple.insert(
                            FiveTuple { proto: 6, local_ip: lip, local_port: lp, remote_ip: rip, remote_port: rp },
                            (row.owning_pid, exe),
                        );
                    }
                    tcp_count += 1;
                }
            }
        }

        // UDP IPv4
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
                    let exe = self.resolve_exe(row.owning_pid);
                    self.by_local.insert(LocalSock { proto: 17, local_port: lp }, (row.owning_pid, exe));
                    udp_count += 1;
                }
            }
        }

        // UDP IPv6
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
                    let exe = self.resolve_exe(row.owning_pid);
                    self.by_local.insert(LocalSock { proto: 17, local_port: lp }, (row.owning_pid, exe));
                    udp_count += 1;
                }
            }
        }

        Ok((tcp_count, udp_count))
    }

    fn lookup(&self, tuple: &FiveTuple) -> Option<(u32, String)> {
        if let Some(hit) = self.by_tuple.get(tuple) {
            return Some(hit.clone());
        }
        self.by_local
            .get(&LocalSock {
                proto: tuple.proto,
                local_port: tuple.local_port,
            })
            .cloned()
    }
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

fn get_exe_name(pid: u32) -> Option<String> {
    if pid == 0 || pid == 4 {
        return Some("System".into());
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
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
    }
}

fn windivert_ip_to_std(raw: [u32; 4], ipv6: bool) -> IpAddr {
    if !ipv6 {
        // WinDivert stores IPv4 in host-byte-order word[0]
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
        (proto, IpAddr::V6(Ipv6Addr::from(s)), IpAddr::V6(Ipv6Addr::from(d)), 40)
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

fn app_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run_probe_tables(api: &WinDivertApi) {
    println!("=== PoC Step 1: Dynamic WinDivert.dll load + IPHelper socket snapshot ===");
    println!("[OK] Loaded bin/WinDivert.dll and resolved all 5 WinDivert 2.2 exports.");

    let mut table = SocketTable::default();
    match table.seed_from_iphelper() {
        Ok((tcp, udp)) => {
            println!(
                "[OK] IPHelper snapshot: {tcp} TCP entries, {udp} UDP entries ({} unique 5-tuples, {} local ports).",
                table.by_tuple.len(),
                table.by_local.len()
            );
            let mut by_exe: HashMap<String, usize> = HashMap::new();
            for (_, exe) in table.by_local.values() {
                *by_exe.entry(exe.clone()).or_default() += 1;
            }
            let mut top: Vec<(String, usize)> = by_exe.into_iter().collect();
            top.sort_by(|a, b| b.1.cmp(&a.1));
            println!("Top active socket owners:");
            for (exe, cnt) in top.into_iter().take(10) {
                println!("  {exe:<28} {cnt} sockets");
            }
        }
        Err(e) => println!("[FAIL] IPHelper snapshot failed: {e}"),
    }

    println!("\nChecking WinDivertOpen privilege gate:");
    match api.open_handle("false", WINDIVERT_LAYER_NETWORK, 0, WINDIVERT_FLAG_SEND_ONLY) {
        Ok(h) => {
            println!("[OK] WinDivertOpen succeeded (process is elevated Administrator).");
            api.shutdown_and_close(h);
        }
        Err(code) => {
            println!("[INFO] WinDivertOpen returned Win32 error {code} (5 = ERROR_ACCESS_DENIED; run elevated for live driver tests).");
        }
    }
}

fn spawn_socket_and_flow_trackers(
    api: Arc<WinDivertApi>,
    table: Arc<RwLock<SocketTable>>,
    stop: Arc<AtomicBool>,
) -> Result<(isize, isize), String> {
    let h_sock = api
        .open_handle(
            "event == CONNECT or event == BIND or event == ACCEPT or event == CLOSE",
            WINDIVERT_LAYER_SOCKET,
            0,
            WINDIVERT_FLAG_SNIFF | WINDIVERT_FLAG_RECV_ONLY,
        )
        .map_err(|e| format!("WinDivertOpen(SOCKET) failed: Win32 error {e}"))?;

    let h_flow = api
        .open_handle(
            "true",
            WINDIVERT_LAYER_FLOW,
            0,
            WINDIVERT_FLAG_SNIFF | WINDIVERT_FLAG_RECV_ONLY,
        )
        .map_err(|e| {
            api.shutdown_and_close(h_sock);
            format!("WinDivertOpen(FLOW) failed: Win32 error {e}")
        })?;

    for (label, handle) in [("SOCKET", h_sock), ("FLOW", h_flow)] {
        let api_c = Arc::clone(&api);
        let tab_c = Arc::clone(&table);
        let stop_c = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut addr = WinDivertAddress::default();
            while !stop_c.load(Ordering::Relaxed) {
                let mut recv_len = 0u32;
                let ok = unsafe {
                    (api_c.recv)(handle, std::ptr::null_mut(), 0, &mut recv_len, &mut addr)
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
                let lip = windivert_ip_to_std(lraw, ipv6);
                let rip = windivert_ip_to_std(rraw, ipv6);
                let tuple = FiveTuple {
                    proto,
                    local_ip: lip,
                    local_port: lport,
                    remote_ip: rip,
                    remote_port: rport,
                };
                if let Ok(mut g) = tab_c.write() {
                    match ev {
                        WINDIVERT_EVENT_SOCKET_BIND
                        | WINDIVERT_EVENT_SOCKET_CONNECT
                        | WINDIVERT_EVENT_SOCKET_ACCEPT
                        | WINDIVERT_EVENT_FLOW_ESTABLISHED => {
                            // Never let kernel-reinjected flows (PID 0 / 4) clobber a real user PID.
                            if pid <= 4 {
                                if lport != 0 && g.by_local.contains_key(&LocalSock { proto, local_port: lport }) {
                                    continue;
                                }
                                if rport != 0 && g.by_tuple.contains_key(&tuple) {
                                    continue;
                                }
                            }
                            let exe = g.resolve_exe(pid);
                            if lport != 0 {
                                let should_write = match g.by_local.get(&LocalSock { proto, local_port: lport }) {
                                    Some((existing_pid, _)) if *existing_pid > 4 && pid <= 4 => false,
                                    _ => true,
                                };
                                if should_write {
                                    g.by_local.insert(LocalSock { proto, local_port: lport }, (pid, exe.clone()));
                                }
                            }
                            if rport != 0 {
                                let should_write = match g.by_tuple.get(&tuple) {
                                    Some((existing_pid, _)) if *existing_pid > 4 && pid <= 4 => false,
                                    _ => true,
                                };
                                if should_write {
                                    g.by_tuple.insert(tuple, (pid, exe));
                                }
                            }
                        }
                        WINDIVERT_EVENT_SOCKET_CLOSE | WINDIVERT_EVENT_FLOW_DELETED => {
                            if pid > 4 {
                                g.by_tuple.remove(&tuple);
                            }
                        }
                        _ => {}
                    }
                }
            }
            let _ = label;
        });
    }

    Ok((h_sock, h_flow))
}

fn run_self_test(api: Arc<WinDivertApi>) -> Result<(), String> {
    println!("=== PoC Step 2: Live Dual-Priority WinDivert Gate Self-Test ===");

    let table = Arc::new(RwLock::new(SocketTable::default()));
    {
        let mut g = table.write().unwrap();
        let (t, u) = g.seed_from_iphelper()?;
        println!("[OK] Seeded socket table: {t} TCP, {u} UDP.");
    }

    let stop = Arc::new(AtomicBool::new(false));
    let (h_sock, h_flow) = spawn_socket_and_flow_trackers(Arc::clone(&api), Arc::clone(&table), Arc::clone(&stop))?;
    println!("[OK] Opened WINDIVERT_LAYER_SOCKET + WINDIVERT_LAYER_FLOW sniffers.");

    // Gate handle at priority +1000 (runs BEFORE winws/winws2 at priority 0).
    let filter_net = "!impostor and !loopback and tcp.DstPort == 443 and outbound";
    let h_gate_recv = api
        .open_handle(filter_net, WINDIVERT_LAYER_NETWORK, 1000, 0)
        .map_err(|e| format!("open gate_recv (+1000) failed: {e}"))?;
    // Bypass inject-only handle at priority -1000 (runs AFTER winws/winws2 at priority 0, so winws skips it).
    let h_gate_bypass = api
        .open_handle("false", WINDIVERT_LAYER_NETWORK, -1000, WINDIVERT_FLAG_SEND_ONLY)
        .map_err(|e| format!("open gate_bypass (-1000 SEND_ONLY) failed: {e}"))?;
    // Simulated winws/winws2 handle at priority 0 with identical `!impostor and !loopback` filter.
    let h_sim_winws = api
        .open_handle(filter_net, WINDIVERT_LAYER_NETWORK, 0, WINDIVERT_FLAG_SNIFF | WINDIVERT_FLAG_RECV_ONLY)
        .map_err(|e| format!("open sim_winws (0) failed: {e}"))?;
    println!("[OK] Opened gate_recv (+1000), gate_bypass (-1000 SEND_ONLY), sim_winws (0).");

    let excluded_exe = "curl.exe";
    let gate_bypassed_cnt = Arc::new(AtomicU64::new(0));
    let gate_passed_cnt = Arc::new(AtomicU64::new(0));
    let sim_seen_excluded = Arc::new(AtomicU64::new(0));
    let sim_seen_included = Arc::new(AtomicU64::new(0));
    let sim_seen_impostor = Arc::new(AtomicU64::new(0));

    // Thread A: gate_recv (+1000)
    let t_gate = {
        let api_c = Arc::clone(&api);
        let tab_c = Arc::clone(&table);
        let stop_c = Arc::clone(&stop);
        let byp_c = Arc::clone(&gate_bypassed_cnt);
        let pass_c = Arc::clone(&gate_passed_cnt);
        std::thread::spawn(move || {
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
                let is_excluded = parse_packet_tuple(pkt, addr.outbound())
                    .and_then(|t| tab_c.read().ok().and_then(|g| g.lookup(&t)))
                    .map(|(_, exe)| exe.eq_ignore_ascii_case(excluded_exe))
                    .unwrap_or(false);

                let target_handle = if is_excluded {
                    byp_c.fetch_add(1, Ordering::Relaxed);
                    h_gate_bypass
                } else {
                    pass_c.fetch_add(1, Ordering::Relaxed);
                    h_gate_recv
                };
                // Keep Impostor=0; kernel priority ordering handles skipping winws cleanly!
                addr.set_impostor(false);
                let mut slen = 0u32;
                unsafe {
                    let _ = (api_c.send)(
                        target_handle,
                        pkt.as_ptr() as *const c_void,
                        rlen,
                        &mut slen,
                        &addr,
                    );
                }
            }
        })
    };

    // Thread B: simulated winws (priority 0 observer)
    let t_sim = {
        let api_c = Arc::clone(&api);
        let tab_c = Arc::clone(&table);
        let stop_c = Arc::clone(&stop);
        let se = Arc::clone(&sim_seen_excluded);
        let si = Arc::clone(&sim_seen_included);
        let simp = Arc::clone(&sim_seen_impostor);
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 65535];
            let mut addr = WinDivertAddress::default();
            while !stop_c.load(Ordering::Relaxed) {
                let mut rlen = 0u32;
                let ok = unsafe {
                    (api_c.recv)(
                        h_sim_winws,
                        buf.as_mut_ptr() as *mut c_void,
                        buf.len() as u32,
                        &mut rlen,
                        &mut addr,
                    )
                };
                if ok == 0 {
                    break;
                }
                if addr.impostor() {
                    simp.fetch_add(1, Ordering::Relaxed);
                }
                let pkt = &buf[..rlen as usize];
                let owner = parse_packet_tuple(pkt, addr.outbound())
                    .and_then(|t| tab_c.read().ok().and_then(|g| g.lookup(&t)))
                    .map(|(_, exe)| exe)
                    .unwrap_or_default();
                if owner.eq_ignore_ascii_case(excluded_exe) {
                    se.fetch_add(1, Ordering::Relaxed);
                } else if owner.contains("poc_app_split") {
                    si.fetch_add(1, Ordering::Relaxed);
                }
            }
        })
    };

    std::thread::sleep(Duration::from_millis(200));

    // Fire 1: EXCLUDED process (`curl.exe`) -> should bypass sim_winws completely!
    let t0 = Instant::now();
    let curl_out = Command::new("curl.exe")
        .args(["--noproxy", "*", "-s", "-o", "NUL", "-w", "%{http_code}", "-m", "6", "https://cp.cloudflare.com/generate_204"])
        .output()
        .map_err(|e| format!("spawn curl.exe: {e}"))?;
    let curl_code = String::from_utf8_lossy(&curl_out.stdout).trim().to_string();
    println!("[TEST 1] Excluded curl.exe -> HTTP {curl_code} ({} ms)", t0.elapsed().as_millis());

    // Fire 2: INCLUDED process (this poc_app_split.exe via ureq) -> should reach sim_winws with Impostor=0!
    let t1 = Instant::now();
    let resp = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .build()
        .get("https://cp.cloudflare.com/generate_204")
        .call();
    let own_code = match resp {
        Ok(r) => r.status().to_string(),
        Err(ureq::Error::Status(c, _)) => c.to_string(),
        Err(e) => format!("ERR({e})"),
    };
    println!("[TEST 2] Included poc_app_split.exe -> HTTP {own_code} ({} ms)", t1.elapsed().as_millis());

    std::thread::sleep(Duration::from_millis(200));
    stop.store(true, Ordering::Relaxed);
    api.shutdown_and_close(h_gate_recv);
    api.shutdown_and_close(h_gate_bypass);
    api.shutdown_and_close(h_sim_winws);
    api.shutdown_and_close(h_sock);
    api.shutdown_and_close(h_flow);
    let _ = t_gate.join();
    let _ = t_sim.join();

    let byp = gate_bypassed_cnt.load(Ordering::Relaxed);
    let pass = gate_passed_cnt.load(Ordering::Relaxed);
    let se = sim_seen_excluded.load(Ordering::Relaxed);
    let si = sim_seen_included.load(Ordering::Relaxed);
    let simp = sim_seen_impostor.load(Ordering::Relaxed);

    println!("\n=== PoC Results ===");
    println!("  gate_recv -> bypassed (-1000, curl.exe) : {byp} pkts");
    println!("  gate_recv -> passed   (+1000, others)   : {pass} pkts");
    println!("  sim_winws (0) saw excluded curl.exe     : {se} pkts   (expected: 0)");
    println!("  sim_winws (0) saw included poc_app_split: {si} pkts   (expected: >0)");
    println!("  sim_winws (0) saw Impostor=1 packets    : {simp} pkts (expected: 0)");

    if byp > 0 && se == 0 && si > 0 && simp == 0 {
        println!("\n[PASS] Dual-priority WinDivert gate cleanly isolates excluded apps from priority-0 winws/winws2!");
        Ok(())
    } else {
        Err("Stop-gate assertions failed (check counts above)".into())
    }
}

fn run_live_engine(api: Arc<WinDivertApi>, engine: &str, excluded_exe: &str) -> Result<(), String> {
    let root = app_root();
    let bin_dir = root.join("bin");
    let exe_name = if engine == "winws2" { "winws2.exe" } else { "winws.exe" };
    let engine_exe = bin_dir.join(exe_name);
    if !engine_exe.is_file() {
        return Err(format!("Missing {}", engine_exe.display()));
    }

    println!("=== Live Engine Test: {exe_name} + Dual-Priority Gate (excluding {excluded_exe}) ===");
    let table = Arc::new(RwLock::new(SocketTable::default()));
    table.write().unwrap().seed_from_iphelper()?;
    let stop = Arc::new(AtomicBool::new(false));
    let (h_sock, h_flow) = spawn_socket_and_flow_trackers(Arc::clone(&api), Arc::clone(&table), Arc::clone(&stop))?;

    let filter_net = "!impostor and !loopback and (tcp.DstPort == 443 or tcp.SrcPort == 443)";
    let h_gate_recv = api
        .open_handle(filter_net, WINDIVERT_LAYER_NETWORK, 1000, 0)
        .map_err(|e| format!("open gate_recv (+1000) failed: {e}"))?;
    let h_gate_bypass = api
        .open_handle("false", WINDIVERT_LAYER_NETWORK, -1000, WINDIVERT_FLAG_SEND_ONLY)
        .map_err(|e| format!("open gate_bypass (-1000) failed: {e}"))?;

    let excl_owned = excluded_exe.to_ascii_lowercase();
    let gate_byp = Arc::new(AtomicU64::new(0));
    let gate_pass = Arc::new(AtomicU64::new(0));
    let t_gate = {
        let api_c = Arc::clone(&api);
        let tab_c = Arc::clone(&table);
        let stop_c = Arc::clone(&stop);
        let gb = Arc::clone(&gate_byp);
        let gp = Arc::clone(&gate_pass);
        std::thread::spawn(move || {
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
                let is_excl = parse_packet_tuple(pkt, addr.outbound())
                    .and_then(|t| tab_c.read().ok().and_then(|g| g.lookup(&t)))
                    .map(|(_, exe)| exe.eq_ignore_ascii_case(&excl_owned))
                    .unwrap_or(false);
                let dst = if is_excl {
                    gb.fetch_add(1, Ordering::Relaxed);
                    h_gate_bypass
                } else {
                    gp.fetch_add(1, Ordering::Relaxed);
                    h_gate_recv
                };
                addr.set_impostor(false);
                let mut slen = 0u32;
                unsafe {
                    let _ = (api_c.send)(dst, pkt.as_ptr() as *const c_void, rlen, &mut slen, &addr);
                }
            }
        })
    };

    // Launch real winws.exe / winws2.exe with --debug=@<logfile> so Cygwin flushes immediately.
    let log_file = std::env::temp_dir().join(format!("poc_{engine}_{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log_file);
    let debug_arg = format!("--debug=@{}", log_file.to_string_lossy());

    let mut cmd = Command::new(&engine_exe);
    cmd.current_dir(&bin_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if engine == "winws2" {
        cmd.args([
            debug_arg.as_str(),
            "--wf-tcp-out=443",
            "--lua-init=@zapret-lib.lua",
            "--lua-init=@zapret-antidpi.lua",
            "--filter-tcp=443",
            "--payload=tls_client_hello",
            "--lua-desync=multisplit:pos=2",
        ]);
    } else if engine == "winws-out" {
        cmd.args([
            debug_arg.as_str(),
            "--wf-raw=outbound and !impostor and !loopback and tcp.DstPort == 443",
            "--filter-tcp=443",
            "--hostlist-domains=ya.ru,cp.cloudflare.com",
            "--dpi-desync=multisplit",
            "--dpi-desync-split-pos=2",
        ]);
    } else {
        cmd.args([
            debug_arg.as_str(),
            "--wf-tcp=443",
            "--filter-tcp=443",
            "--hostlist-domains=ya.ru,cp.cloudflare.com",
            "--dpi-desync=multisplit",
            "--dpi-desync-split-pos=2",
        ]);
    }
    let mut child = cmd.spawn().map_err(|e| format!("spawn {exe_name}: {e}"))?;
    std::thread::sleep(Duration::from_millis(600));

    // Excluded app (`curl.exe`) vs Included app (`poc_app_split.exe`)
    let curl_out = Command::new("curl.exe")
        .args(["--noproxy", "*", "-s", "-o", "NUL", "-w", "%{http_code}", "-m", "5", "https://cp.cloudflare.com/generate_204"])
        .output()
        .ok();
    let curl_http = curl_out
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "err".into());

    let included_url = "https://ya.ru/";
    let steam_http = match ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .build()
        .get(included_url)
        .call()
    {
        Ok(r) => r.status().to_string(),
        Err(ureq::Error::Status(c, _)) => c.to_string(),
        Err(e) => format!("ERR({e})"),
    };

    std::thread::sleep(Duration::from_millis(400));
    let _ = child.kill();
    let _ = child.wait();

    stop.store(true, Ordering::Relaxed);
    api.shutdown_and_close(h_gate_recv);
    api.shutdown_and_close(h_gate_bypass);
    api.shutdown_and_close(h_sock);
    api.shutdown_and_close(h_flow);
    let _ = t_gate.join();

    let combined = std::fs::read_to_string(&log_file).unwrap_or_default();
    let _ = std::fs::remove_file(&log_file);
    let saw_cf = combined.contains("cp.cloudflare.com");
    let saw_inc = combined.contains("ya.ru");
    let desync_lines = combined
        .lines()
        .filter(|l| {
            l.contains("multisplit")
                || l.contains("splitting")
                || l.contains("desync")
                || l.contains("ya.ru")
        })
        .count();
    println!(
        "HTTP results: excluded curl.exe={curl_http}, included poc_app_split.exe={steam_http}"
    );
    println!(
        "Gate routed: bypassed={} pkts, passed={} pkts",
        gate_byp.load(Ordering::Relaxed),
        gate_pass.load(Ordering::Relaxed)
    );
    println!("{exe_name} debug log size: {} bytes ({desync_lines} matching desync/SNI lines)", combined.len());
    println!("{exe_name} debug log saw excluded cp.cloudflare.com : {saw_cf} (expected: false)");
    println!("{exe_name} debug log saw included ya.ru             : {saw_inc} (expected: true)");

    if !saw_cf && saw_inc {
        println!("[PASS] Real {exe_name} skipped excluded app and processed included app!");
        Ok(())
    } else {
        println!("--- Sample TLS/hostname/split lines from {exe_name} debug log ---");
        for line in combined
            .lines()
            .filter(|l| {
                l.contains("tls")
                    || l.contains("TLS")
                    || l.contains("splitting")
                    || l.contains("desync")
                    || (l.contains("hostname=") && !l.contains("hostname=''"))
            })
            .take(25)
        {
            println!("  {line}");
        }
        Err(format!("Live {exe_name} check did not match expected visibility"))
    }
}

fn run_stress_test(api: Arc<WinDivertApi>) -> Result<(), String> {
    println!("=== PoC Step 3: Symmetry (TCP+UDP, In+Out), Throughput, Errors & Memory ===");

    let table = Arc::new(RwLock::new(SocketTable::default()));
    table.write().unwrap().seed_from_iphelper()?;
    let stop = Arc::new(AtomicBool::new(false));
    let (h_sock, h_flow) =
        spawn_socket_and_flow_trackers(Arc::clone(&api), Arc::clone(&table), Arc::clone(&stop))?;

    let filter_net = "!impostor and !loopback and ((tcp.DstPort == 443 or tcp.SrcPort == 443) or (udp.DstPort == 50000 or udp.SrcPort == 50000))";
    let h_gate_recv = api
        .open_handle(filter_net, WINDIVERT_LAYER_NETWORK, 1000, 0)
        .map_err(|e| format!("open gate_recv (+1000): {e}"))?;
    let h_gate_bypass = api
        .open_handle("false", WINDIVERT_LAYER_NETWORK, -1000, WINDIVERT_FLAG_SEND_ONLY)
        .map_err(|e| format!("open gate_bypass (-1000): {e}"))?;
    let h_sim_winws = api
        .open_handle(
            filter_net,
            WINDIVERT_LAYER_NETWORK,
            0,
            WINDIVERT_FLAG_SNIFF | WINDIVERT_FLAG_RECV_ONLY,
        )
        .map_err(|e| format!("open sim_winws (0): {e}"))?;

    let excluded_exes = ["curl.exe", "powershell.exe"];
    let send_errors = Arc::new(AtomicU64::new(0));
    let gate_in_byp = Arc::new(AtomicU64::new(0));
    let gate_out_byp = Arc::new(AtomicU64::new(0));
    let gate_udp_byp = Arc::new(AtomicU64::new(0));
    let gate_udp_pass = Arc::new(AtomicU64::new(0));
    let sim_udp_total = Arc::new(AtomicU64::new(0));
    let sim_udp_excl = Arc::new(AtomicU64::new(0));
    let sim_udp_incl = Arc::new(AtomicU64::new(0));
    let sim_tcp_in_excl = Arc::new(AtomicU64::new(0));
    let sim_tcp_out_excl = Arc::new(AtomicU64::new(0));

    let t_gate = {
        let api_c = Arc::clone(&api);
        let tab_c = Arc::clone(&table);
        let stop_c = Arc::clone(&stop);
        let err_c = Arc::clone(&send_errors);
        let in_b = Arc::clone(&gate_in_byp);
        let out_b = Arc::clone(&gate_out_byp);
        let udp_b = Arc::clone(&gate_udp_byp);
        let udp_p = Arc::clone(&gate_udp_pass);
        std::thread::spawn(move || {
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
                let tuple = parse_packet_tuple(pkt, addr.outbound());
                let is_udp = tuple.map(|t| t.proto == 17).unwrap_or(false);
                let is_excl = tuple
                    .and_then(|t| tab_c.read().ok().and_then(|g| g.lookup(&t)))
                    .map(|(_, exe)| {
                        excluded_exes
                            .iter()
                            .any(|e| exe.eq_ignore_ascii_case(e))
                    })
                    .unwrap_or(false);

                let dst = if is_excl {
                    if is_udp {
                        udp_b.fetch_add(1, Ordering::Relaxed);
                    } else if addr.outbound() {
                        out_b.fetch_add(1, Ordering::Relaxed);
                    } else {
                        in_b.fetch_add(1, Ordering::Relaxed);
                    }
                    h_gate_bypass
                } else {
                    if is_udp {
                        udp_p.fetch_add(1, Ordering::Relaxed);
                    }
                    h_gate_recv
                };
                addr.set_impostor(false);
                let mut slen = 0u32;
                let sent = unsafe {
                    (api_c.send)(dst, pkt.as_ptr() as *const c_void, rlen, &mut slen, &addr)
                };
                if sent == 0 {
                    err_c.fetch_add(1, Ordering::Relaxed);
                }
            }
        })
    };

    let t_sim = {
        let api_c = Arc::clone(&api);
        let tab_c = Arc::clone(&table);
        let stop_c = Arc::clone(&stop);
        let su_t = Arc::clone(&sim_udp_total);
        let su_e = Arc::clone(&sim_udp_excl);
        let su_i = Arc::clone(&sim_udp_incl);
        let st_ie = Arc::clone(&sim_tcp_in_excl);
        let st_oe = Arc::clone(&sim_tcp_out_excl);
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 65535];
            let mut addr = WinDivertAddress::default();
            while !stop_c.load(Ordering::Relaxed) {
                let mut rlen = 0u32;
                let ok = unsafe {
                    (api_c.recv)(
                        h_sim_winws,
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
                let Some(tuple) = parse_packet_tuple(pkt, addr.outbound()) else {
                    continue;
                };
                let owner = tab_c
                    .read()
                    .ok()
                    .and_then(|g| g.lookup(&tuple))
                    .map(|(_, exe)| exe)
                    .unwrap_or_default();
                let is_excl = excluded_exes
                    .iter()
                    .any(|e| owner.eq_ignore_ascii_case(e));
                if tuple.proto == 17 {
                    su_t.fetch_add(1, Ordering::Relaxed);
                    if is_excl {
                        su_e.fetch_add(1, Ordering::Relaxed);
                    } else if owner.contains("poc_app_split") {
                        su_i.fetch_add(1, Ordering::Relaxed);
                    }
                    println!("  [sim_winws UDP] lport={} rport={} owner='{}'", tuple.local_port, tuple.remote_port, owner);
                } else if is_excl {
                    if addr.outbound() {
                        st_oe.fetch_add(1, Ordering::Relaxed);
                    } else {
                        st_ie.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        })
    };

    std::thread::sleep(Duration::from_millis(200));
    let (ws_idle, priv_idle) = zapret_lite::win32::get_process_memory_mb(std::process::id());

    // 1. Unconnected UDP test: excluded powershell.exe vs included poc_app_split.exe -> 1.1.1.1:50000
    let _ = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            "$u = New-Object System.Net.Sockets.UdpClient(0); Start-Sleep -Milliseconds 30; $b = [byte[]](1..64); 1..5 | ForEach-Object { $null = $u.Send($b, $b.Length, '1.1.1.1', 50000); Start-Sleep -Milliseconds 30 }; $u.Close()",
        ])
        .status();
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        std::thread::sleep(Duration::from_millis(30));
        let payload = [0xABu8; 64];
        for _ in 0..5 {
            let _ = sock.send_to(&payload, "1.1.1.1:50000");
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    // 2. Multi-MB HTTPS stream download via excluded curl.exe (tests TCP inbound + outbound symmetry & throughput)
    let dl_start = Instant::now();
    let dl_out = Command::new("curl.exe")
        .args([
            "--noproxy",
            "*",
            "-s",
            "-o",
            "NUL",
            "-w",
            "%{http_code} %{size_download}",
            "-m",
            "15",
            "https://speed.cloudflare.com/__down?bytes=2000000",
        ])
        .output()
        .map_err(|e| format!("curl stream: {e}"))?;
    let dl_ms = dl_start.elapsed().as_millis().max(1);
    let dl_str = String::from_utf8_lossy(&dl_out.stdout).trim().to_string();

    std::thread::sleep(Duration::from_millis(200));
    let (ws_after, priv_after) = zapret_lite::win32::get_process_memory_mb(std::process::id());

    stop.store(true, Ordering::Relaxed);
    api.shutdown_and_close(h_gate_recv);
    api.shutdown_and_close(h_gate_bypass);
    api.shutdown_and_close(h_sim_winws);
    api.shutdown_and_close(h_sock);
    api.shutdown_and_close(h_flow);
    let _ = t_gate.join();
    let _ = t_sim.join();

    let errs = send_errors.load(Ordering::Relaxed);
    let in_b = gate_in_byp.load(Ordering::Relaxed);
    let out_b = gate_out_byp.load(Ordering::Relaxed);
    let u_b = gate_udp_byp.load(Ordering::Relaxed);
    let u_p = gate_udp_pass.load(Ordering::Relaxed);
    let su_e = sim_udp_excl.load(Ordering::Relaxed);
    let su_i = sim_udp_incl.load(Ordering::Relaxed);
    let st_ie = sim_tcp_in_excl.load(Ordering::Relaxed);
    let st_oe = sim_tcp_out_excl.load(Ordering::Relaxed);

    println!("Stream download (excluded curl.exe 2 MB): {dl_str} in {dl_ms} ms");
    println!("TCP excluded bypassed: outbound={out_b}, inbound={in_b}; leaked to sim_winws: out={st_oe}, in={st_ie}");
    println!("UDP (port 50000): excluded_bypassed={u_b}, included_passed={u_p}; sim_winws saw total={}, excl={su_e} (exp 0), incl={su_i} (exp >0)", sim_udp_total.load(Ordering::Relaxed));
    println!("WinDivertSend errors (TTL=0/unreachable): {errs} (expected: 0)");
    println!(
        "Memory RSS / Private: idle={ws_idle:.2}/{priv_idle:.2} MB -> after 2MB stream={ws_after:.2}/{priv_after:.2} MB"
    );

    if errs == 0 && out_b > 0 && in_b > 0 && st_oe == 0 && st_ie == 0 && u_b > 0 && su_e == 0 && su_i > 0 {
        println!("[PASS] Full symmetry (TCP In/Out + unconnected UDP), 0 send/TTL errors, minimal RAM!");
        Ok(())
    } else {
        Err("Stress/symmetry check failed (inspect metrics above)".into())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dll_path = app_root().join("bin").join("WinDivert.dll");
    let api = Arc::new(WinDivertApi::load(&dll_path).expect("failed to load bin/WinDivert.dll"));

    if args.iter().any(|a| a == "--self-test") {
        if let Err(e) = run_self_test(api) {
            eprintln!("[FAIL] {e}");
            std::process::exit(1);
        }
    } else if args.iter().any(|a| a == "--stress-test") {
        if let Err(e) = run_stress_test(api) {
            eprintln!("[FAIL] {e}");
            std::process::exit(1);
        }
    } else if let Some(pos) = args.iter().position(|a| a == "--live-engine") {
        let engine = args.get(pos + 1).map(String::as_str).unwrap_or("winws2");
        let excl = args
            .iter()
            .position(|a| a == "--exclude")
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
            .unwrap_or("curl.exe");
        if let Err(e) = run_live_engine(api, engine, excl) {
            eprintln!("[FAIL] {e}");
            std::process::exit(1);
        }
    } else {
        run_probe_tables(&api);
    }
}
