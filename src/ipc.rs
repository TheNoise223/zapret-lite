use crate::app_split::RunningAppInfo;
use crate::config::Settings;
use crate::i18n::LangMode;
use crate::lists::ListMeta;
use crate::probes::{DiagnosticsReport, StrategyProbeResult};
use crate::strategies::StrategyMeta;
use crate::strategy_sync::SyncReport;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};

pub const PIPE_NAME: &str = r"\\.\pipe\zapret-lite-svc";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Status,
    Start,
    Stop,
    Restart,
    SetStrategy { strategy_id: String },
    SetSettings { settings: Settings },
    GetLogs,
    ClearLogs,
    RunProbe,
    AutoTune {
        #[serde(default)]
        strategy_ids: Option<Vec<String>>,
    },
    CancelAutoTune,
    ListStrategies,
    SyncStrategies,
    ListMeta,
    ReadList { name: String },
    WriteList { name: String, content: String },
    PruneAutoList,
    ClearAutoList,
    ListRunningApps,
    RepairDriver,
    SetAutostart { enabled: bool },
    SetLanguage { mode: LangMode },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusPayload {
    pub running: bool,
    pub pid: Option<u32>,
    pub engine: String,
    pub strategy_id: String,
    pub uptime_secs: u64,
    pub engine_ws_mb: f32,
    pub engine_priv_mb: f32,
    pub daemon_ws_mb: f32,
    pub daemon_priv_mb: f32,
    pub settings: Settings,
    pub autostart_enabled: bool,
    pub elevated: bool,
    pub windivert_running: bool,
    pub last_error: Option<String>,
    pub last_probe: Option<DiagnosticsReport>,
    pub watchdog_status: String,
    #[serde(default)]
    pub spotify_rpc_available: bool,
    #[serde(default)]
    pub spotify_rpc_status: String,
    #[serde(default)]
    pub smart_hosts_active: bool,
    #[serde(default)]
    pub smart_hosts_status: String,
    #[serde(default)]
    pub youtube_throttle_status: String,
    #[serde(default)]
    pub external_hosts_warnings: Vec<String>,
    #[serde(default)]
    pub system_proxy_warning: Option<String>,
    #[serde(default)]
    pub app_split_active: bool,
    #[serde(default)]
    pub app_split_status: String,
    pub auto_tune_running: bool,
    #[serde(default)]
    pub auto_tune_done: usize,
    #[serde(default)]
    pub auto_tune_total: usize,
    #[serde(default)]
    pub auto_tune_current: Option<String>,
    pub app_root: String,
    pub strategies_count: usize,
    #[serde(default)]
    pub daemon_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Ok,
    Error { message: String },
    Status(StatusPayload),
    Logs { lines: Vec<String> },
    Probe { report: DiagnosticsReport },
    AutoTuneResult {
        results: Vec<StrategyProbeResult>,
        applied_strategy: Option<String>,
    },
    Strategies { items: Vec<StrategyMeta> },
    SyncDone {
        report: SyncReport,
        items: Vec<StrategyMeta>,
    },
    Lists { items: Vec<ListMeta> },
    ListContent { name: String, content: String },
    ListSaved { name: String, entries: usize },
    AutoListUpdated { removed: usize, remaining: usize },
    RunningApps { items: Vec<RunningAppInfo> },
    DriverRepaired { message: String },
}

pub fn send_request(req: &Request) -> Result<Response, String> {
    send_request_timeout(req, Duration::from_secs(3))
}

pub fn send_request_timeout(req: &Request, wait_pipe: Duration) -> Result<Response, String> {
    let deadline = Instant::now() + wait_pipe;
    let mut file = loop {
        match OpenOptions::new().read(true).write(true).open(PIPE_NAME) {
            Ok(f) => break f,
            Err(e) => {
                if matches!(e.raw_os_error(), Some(231)) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                return Err(if crate::i18n::is_en() {
                    format!("zapret-lite-svc daemon unavailable: {e}")
                } else {
                    format!("Служба zapret-lite-svc недоступна: {e}")
                });
            }
        }
    };

    let line = serde_json::to_string(req).map_err(|e| format!("serialize request: {e}"))?;
    file.write_all(line.as_bytes())
        .and_then(|_| file.write_all(b"\n"))
        .and_then(|_| file.flush())
        .map_err(|e| format!("write pipe: {e}"))?;

    let mut reader = BufReader::new(file);
    let mut resp_line = String::new();
    let n = reader
        .read_line(&mut resp_line)
        .map_err(|e| format!("read pipe: {e}"))?;
    if n == 0 {
        return Err(crate::i18n::tr("Пустой ответ от службы", "Empty response from daemon").to_string());
    }
    serde_json::from_str::<Response>(resp_line.trim_start_matches('\u{FEFF}'))
        .map_err(|e| format!("parse response: {e}"))
}

pub fn is_daemon_alive() -> bool {
    matches!(
        send_request_timeout(&Request::Status, Duration::from_millis(250)),
        Ok(Response::Status(_))
    )
}
