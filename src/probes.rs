use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEEP_TARGET_BYTES: u64 = 48 * 1024;
const DEEP_PASS_BYTES: u64 = 32 * 1024;
const DEEP_DEADLINE: Duration = Duration::from_secs(10);
pub const GOOGLEVIDEO_REPORT_MAPPING_URL: &str =
    "https://redirector.googlevideo.com/report_mapping";
const REPORT_MAPPING_READ_BYTES: usize = 512;

/// Everyday non-blocked HTTPS endpoints used as AutoTune canaries to detect
/// strategies that break normal services (e.g. via broad CDN IP filters).
pub const CANARY_TARGETS: &[(&str, &str)] = &[
    ("Cloudflare", "https://cp.cloudflare.com/generate_204"),
    ("Steam Store", "https://store.steampowered.com/"),
    ("Spotify", "https://open.spotify.com/"),
    ("Fastly", "https://www.fastly.com/"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProbeStatus {
    Operational,
    Degraded,
    Blocked,
}

impl ProbeStatus {
    pub fn score(self) -> u32 {
        match self {
            Self::Operational => 2,
            Self::Degraded => 1,
            Self::Blocked => 0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Operational => "OK",
            Self::Degraded => crate::i18n::tr("Медленно/обрыв", "Slow/drop"),
            Self::Blocked => crate::i18n::tr("Недоступно", "Unavailable"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeMetric {
    pub target: String,
    pub status: ProbeStatus,
    pub latency_ms: Option<u64>,
    pub http_status: Option<u16>,
    pub bytes_read: u64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsReport {
    pub youtube: ProbeMetric,
    #[serde(default)]
    pub googlevideo: Option<ProbeMetric>,
    pub discord: ProbeMetric,
    pub discord_voice: ProbeMetric,
    pub telegram: ProbeMetric,
    #[serde(default)]
    pub twitter: Option<ProbeMetric>,
    pub cloudflare: ProbeMetric,
    #[serde(default)]
    pub malw_link: Option<ProbeMetric>,
    #[serde(default)]
    pub geohide: Option<ProbeMetric>,
    #[serde(default)]
    pub canaries: Vec<ProbeMetric>,
    pub timestamp_epoch: u64,
}

impl DiagnosticsReport {
    /// Only YouTube and Discord Gateway decide degradation (voice HTTP endpoint
    /// is not real UDP voice and may report non-2xx even while calls work).
    pub fn degraded_services(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.youtube.status != ProbeStatus::Operational {
            out.push("YouTube");
        }
        if self.discord.status != ProbeStatus::Operational {
            out.push("Discord");
        }
        out
    }

    pub fn yt_discord_score(&self) -> u32 {
        self.youtube.status.score() + self.discord.status.score()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategyProbeResult {
    pub strategy_id: String,
    pub strategy_name: String,
    pub youtube: ProbeMetric,
    pub discord: ProbeMetric,
    #[serde(default)]
    pub telegram: Option<ProbeMetric>,
    #[serde(default)]
    pub twitter: Option<ProbeMetric>,
    #[serde(default)]
    pub canary_regressions: u32,
    #[serde(default)]
    pub canaries: Vec<ProbeMetric>,
    pub score: u32,
    pub average_ms: Option<u64>,
    pub error: Option<String>,
}

impl StrategyProbeResult {
    pub fn max_score(&self) -> u32 {
        4 + if self.telegram.is_some() { 2 } else { 0 } + if self.twitter.is_some() { 2 } else { 0 }
    }

    pub fn core_score(&self) -> u32 {
        self.youtube.status.score() + self.discord.status.score()
    }

    pub fn operational_count(&self) -> u32 {
        let mut n = 0;
        if self.youtube.status == ProbeStatus::Operational {
            n += 1;
        }
        if self.discord.status == ProbeStatus::Operational {
            n += 1;
        }
        if matches!(self.telegram.as_ref().map(|m| m.status), Some(ProbeStatus::Operational)) {
            n += 1;
        }
        if matches!(self.twitter.as_ref().map(|m| m.status), Some(ProbeStatus::Operational)) {
            n += 1;
        }
        n
    }

    /// Higher tuple is better: zero canary regressions first, then core (YT+DC) availability,
    /// total availability (YT+DC+TG), count of truly Operational endpoints, then lowest latency.
    pub fn rank_key(
        &self,
    ) -> (
        std::cmp::Reverse<u32>,
        u32,
        u32,
        u32,
        std::cmp::Reverse<u64>,
    ) {
        (
            std::cmp::Reverse(self.canary_regressions),
            self.core_score(),
            self.score,
            self.operational_count(),
            std::cmp::Reverse(self.average_ms.unwrap_or(u64::MAX)),
        )
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(5))
        .timeout(DEEP_DEADLINE)
        .redirects(3)
        .user_agent("zapret-lite/0.1")
        .build()
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn probe_url(agent: &ureq::Agent, name: &str, url: &str, deep_body: bool) -> ProbeMetric {
    let start = Instant::now();
    let res = agent.get(url).call();
    let elapsed_ms = start.elapsed().as_millis() as u64;

    match res {
        Ok(resp) => {
            let code = resp.status();
            let http_ok = (200..400).contains(&code);
            let mut bytes_read = 0u64;
            let mut stalled = false;

            if deep_body && http_ok {
                let mut reader = resp.into_reader();
                let mut buf = [0u8; 8192];
                let deadline = Instant::now() + DEEP_DEADLINE;
                let mut eof = false;
                while bytes_read < DEEP_TARGET_BYTES && Instant::now() < deadline {
                    match reader.read(&mut buf) {
                        Ok(0) => {
                            eof = true;
                            break;
                        }
                        Ok(n) => bytes_read += n as u64,
                        Err(_) => {
                            stalled = true;
                            break;
                        }
                    }
                }
                if bytes_read < DEEP_PASS_BYTES && !eof {
                    stalled = true;
                }
            }

            let total_ms = start.elapsed().as_millis() as u64;
            let (status, message) = if stalled {
                (
                    ProbeStatus::Degraded,
                    if crate::i18n::is_en() {
                        format!("Body stalled/dropped after {bytes_read} bytes ({total_ms} ms)")
                    } else {
                        format!("Обрыв/зависание тела после {bytes_read} байт ({total_ms} мс)")
                    },
                )
            } else if http_ok {
                if deep_body {
                    (
                        ProbeStatus::Operational,
                        if crate::i18n::is_en() {
                            format!("OK ({total_ms} ms, read {bytes_read} bytes)")
                        } else {
                            format!("OK ({total_ms} мс, прочитано {bytes_read} байт)")
                        },
                    )
                } else {
                    (
                        ProbeStatus::Operational,
                        if crate::i18n::is_en() {
                            format!("OK ({elapsed_ms} ms)")
                        } else {
                            format!("OK ({elapsed_ms} мс)")
                        },
                    )
                }
            } else {
                (
                    ProbeStatus::Degraded,
                    if crate::i18n::is_en() {
                        format!("HTTP {code} ({elapsed_ms} ms)")
                    } else {
                        format!("HTTP {code} ({elapsed_ms} мс)")
                    },
                )
            };

            ProbeMetric {
                target: name.to_string(),
                status,
                latency_ms: Some(total_ms),
                http_status: Some(code),
                bytes_read,
                message,
            }
        }
        Err(ureq::Error::Status(code, _)) => ProbeMetric {
            target: name.to_string(),
            status: ProbeStatus::Degraded,
            latency_ms: Some(elapsed_ms),
            http_status: Some(code),
            bytes_read: 0,
            message: if crate::i18n::is_en() {
                format!("HTTP {code} ({elapsed_ms} ms)")
            } else {
                format!("HTTP {code} ({elapsed_ms} мс)")
            },
        },
        Err(e) => ProbeMetric {
            target: name.to_string(),
            status: ProbeStatus::Blocked,
            latency_ms: None,
            http_status: None,
            bytes_read: 0,
            message: if crate::i18n::is_en() {
                format!("TCP/TLS/DPI error: {e}")
            } else {
                format!("Ошибка TCP/TLS/DPI: {e}")
            },
        },
    }
}

/// Canary probe semantics: any HTTP status (including 403/451 geo-block responses) proves
/// TCP+TLS transport is intact (`Operational`). Only transport/TLS/timeout errors count as regression (`Blocked`).
pub fn probe_canary(agent: &ureq::Agent, name: &str, url: &str) -> ProbeMetric {
    let start = Instant::now();
    let res = agent.get(url).call();
    let elapsed_ms = start.elapsed().as_millis() as u64;

    match res {
        Ok(resp) => {
            let code = resp.status();
            let message = if (200..400).contains(&code) {
                if crate::i18n::is_en() {
                    format!("OK ({elapsed_ms} ms)")
                } else {
                    format!("OK ({elapsed_ms} мс)")
                }
            } else if crate::i18n::is_en() {
                format!("HTTP {code} (TLS OK, {elapsed_ms} ms)")
            } else {
                format!("HTTP {code} (TLS OK, {elapsed_ms} мс)")
            };
            ProbeMetric {
                target: name.to_string(),
                status: ProbeStatus::Operational,
                latency_ms: Some(elapsed_ms),
                http_status: Some(code),
                bytes_read: 0,
                message,
            }
        }
        Err(ureq::Error::Status(code, _)) => ProbeMetric {
            target: name.to_string(),
            status: ProbeStatus::Operational,
            latency_ms: Some(elapsed_ms),
            http_status: Some(code),
            bytes_read: 0,
            message: if crate::i18n::is_en() {
                format!("HTTP {code} (TLS OK, {elapsed_ms} ms)")
            } else {
                format!("HTTP {code} (TLS OK, {elapsed_ms} мс)")
            },
        },
        Err(e) => ProbeMetric {
            target: name.to_string(),
            status: ProbeStatus::Blocked,
            latency_ms: None,
            http_status: None,
            bytes_read: 0,
            message: if crate::i18n::is_en() {
                format!("Regression ({e})")
            } else {
                format!("Регрессия ({e})")
            },
        },
    }
}

pub fn run_canary_probes_with(
    a: &ureq::Agent,
    targets: &[(&'static str, &'static str)],
) -> Vec<ProbeMetric> {
    if targets.is_empty() {
        return Vec::new();
    }
    let handles: Vec<_> = targets
        .iter()
        .map(|&(name, url)| {
            let ag = a.clone();
            std::thread::spawn(move || probe_canary(&ag, name, url))
        })
        .collect();

    handles
        .into_iter()
        .zip(targets.iter())
        .map(|(h, &(name, _))| {
            h.join().unwrap_or_else(|_| ProbeMetric {
                target: name.into(),
                status: ProbeStatus::Blocked,
                latency_ms: None,
                http_status: None,
                bytes_read: 0,
                message: "Поток канареечной проверки упал".into(),
            })
        })
        .collect()
}

pub fn run_canary_probes(targets: &[(&'static str, &'static str)]) -> Vec<ProbeMetric> {
    if targets.is_empty() {
        return Vec::new();
    }
    run_canary_probes_with(&agent(), targets)
}

/// Runs a baseline canary check (with `winws` stopped) and returns:
/// `(active_targets, skipped_target_names, all_baseline_metrics)`.
pub fn run_canary_baseline() -> (
    Vec<(&'static str, &'static str)>,
    Vec<&'static str>,
    Vec<ProbeMetric>,
) {
    let metrics = run_canary_probes(CANARY_TARGETS);
    let mut active = Vec::new();
    let mut skipped = Vec::new();
    for (&target, metric) in CANARY_TARGETS.iter().zip(metrics.iter()) {
        if metric.http_status.is_some() {
            active.push(target);
        } else {
            skipped.push(target.0);
        }
    }
    (active, skipped, metrics)
}

pub fn run_quick_health() -> (ProbeMetric, ProbeMetric) {
    let a = agent();
    let yt_a = a.clone();
    let h_yt = std::thread::spawn(move || {
        probe_url(&yt_a, "YouTube (deep 48 KB)", "https://www.youtube.com/", true)
    });
    let dc = probe_url(&a, "Discord Gateway", "https://discord.com/api/v10/gateway", false);
    let yt = h_yt.join().unwrap_or_else(|_| ProbeMetric {
        target: "YouTube (deep 48 KB)".into(),
        status: ProbeStatus::Blocked,
        latency_ms: None,
        http_status: None,
        bytes_read: 0,
        message: "Поток проверки завершился с ошибкой".into(),
    });
    (yt, dc)
}

/// Probes YouTube (deep 48 KB), Discord Gateway, and Telegram Web in parallel
/// for scoring auto-tune candidates on availability + latency.
pub fn run_strategy_probe_with(a: &ureq::Agent) -> (ProbeMetric, ProbeMetric, ProbeMetric) {
    let specs: [(&str, &str, bool); 3] = [
        ("YouTube (deep 48 KB)", "https://www.youtube.com/", true),
        ("Discord Gateway", "https://discord.com/api/v10/gateway", false),
        ("Telegram Web", "https://web.telegram.org", false),
    ];

    let handles: Vec<_> = specs
        .into_iter()
        .map(|(name, url, deep)| {
            let ag = a.clone();
            std::thread::spawn(move || probe_url(&ag, name, url, deep))
        })
        .collect();

    let mut results: Vec<ProbeMetric> = handles
        .into_iter()
        .map(|h| {
            h.join().unwrap_or_else(|_| ProbeMetric {
                target: "unknown".into(),
                status: ProbeStatus::Blocked,
                latency_ms: None,
                http_status: None,
                bytes_read: 0,
                message: "Поток проверки упал".into(),
            })
        })
        .collect();

    let telegram = results.pop().unwrap();
    let discord = results.pop().unwrap();
    let youtube = results.pop().unwrap();
    (youtube, discord, telegram)
}

pub fn run_strategy_probe() -> (ProbeMetric, ProbeMetric, ProbeMetric) {
    run_strategy_probe_with(&agent())
}

/// Parses the first line of `redirector.googlevideo.com/report_mapping`
/// (`"<ip> => <cluster> (<cidr>)"`) into `(ip, cluster)`.
pub fn parse_report_mapping_summary(body: &str) -> Option<(String, String)> {
    let first = body.lines().map(str::trim).find(|l| !l.is_empty())?;
    let (ip, rest) = first.split_once("=>")?;
    let ip = ip.trim();
    let cluster = rest.split_whitespace().next()?;
    if ip.is_empty() || cluster.is_empty() {
        return None;
    }
    Some((ip.to_string(), cluster.to_string()))
}

/// Probes `redirector.googlevideo.com/report_mapping` reading only the first
/// 512 bytes so diagnostics surface the active GGC cluster and egress IP.
pub fn probe_googlevideo_cdn(agent: &ureq::Agent) -> ProbeMetric {
    let name = "YouTube GGC (googlevideo)";
    let start = Instant::now();
    let res = agent.get(GOOGLEVIDEO_REPORT_MAPPING_URL).call();
    let elapsed_ms = start.elapsed().as_millis() as u64;

    match res {
        Ok(resp) => {
            let code = resp.status();
            let http_ok = (200..400).contains(&code);
            let mut buf = [0u8; REPORT_MAPPING_READ_BYTES];
            let mut read = 0usize;
            if http_ok {
                let mut reader = resp.into_reader();
                while read < buf.len() {
                    match reader.read(&mut buf[read..]) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            read += n;
                            if buf[..read].contains(&b'\n') {
                                break;
                            }
                        }
                    }
                }
            }
            let total_ms = start.elapsed().as_millis() as u64;
            let text = String::from_utf8_lossy(&buf[..read]);
            let (status, message) = if http_ok {
                match parse_report_mapping_summary(&text) {
                    Some((ip, cluster)) => (
                        ProbeStatus::Operational,
                        if crate::i18n::is_en() {
                            format!("OK ({total_ms} ms · {cluster}, {ip})")
                        } else {
                            format!("OK ({total_ms} мс · {cluster}, {ip})")
                        },
                    ),
                    None => (
                        ProbeStatus::Operational,
                        if crate::i18n::is_en() {
                            format!("OK ({total_ms} ms)")
                        } else {
                            format!("OK ({total_ms} мс)")
                        },
                    ),
                }
            } else {
                (
                    ProbeStatus::Degraded,
                    if crate::i18n::is_en() {
                        format!("HTTP {code} ({elapsed_ms} ms)")
                    } else {
                        format!("HTTP {code} ({elapsed_ms} мс)")
                    },
                )
            };
            ProbeMetric {
                target: name.to_string(),
                status,
                latency_ms: Some(total_ms),
                http_status: Some(code),
                bytes_read: read as u64,
                message,
            }
        }
        Err(ureq::Error::Status(code, _)) => ProbeMetric {
            target: name.to_string(),
            status: ProbeStatus::Degraded,
            latency_ms: Some(elapsed_ms),
            http_status: Some(code),
            bytes_read: 0,
            message: if crate::i18n::is_en() {
                format!("HTTP {code} ({elapsed_ms} ms)")
            } else {
                format!("HTTP {code} ({elapsed_ms} мс)")
            },
        },
        Err(e) => ProbeMetric {
            target: name.to_string(),
            status: ProbeStatus::Blocked,
            latency_ms: None,
            http_status: None,
            bytes_read: 0,
            message: if crate::i18n::is_en() {
                format!("TCP/TLS/DPI error: {e}")
            } else {
                format!("Ошибка TCP/TLS/DPI: {e}")
            },
        },
    }
}

pub fn run_full_diagnostics() -> DiagnosticsReport {
    let a = agent();
    let gv_agent = a.clone();
    let gv_handle = std::thread::spawn(move || probe_googlevideo_cdn(&gv_agent));
    let specs: [(&str, &str, bool); 7] = [
        ("YouTube (deep 48 KB)", "https://www.youtube.com/", true),
        ("Discord Gateway", "https://discord.com/api/v10/gateway", false),
        ("Discord Voice", "https://discord.com/api/v10/voice/regions", false),
        ("Telegram Web", "https://web.telegram.org", false),
        ("Cloudflare", "https://1.1.1.1", false),
        ("MALW.link (SmartHosts)", crate::smart_hosts::MALW_HOSTS_URL, false),
        ("GeoHide (SmartHosts)", crate::smart_hosts::GEOHIDE_HOSTS_URL, false),
    ];

    let handles: Vec<_> = specs
        .into_iter()
        .map(|(name, url, deep)| {
            let ag = a.clone();
            std::thread::spawn(move || probe_url(&ag, name, url, deep))
        })
        .collect();

    let canary_agent = a.clone();
    let canary_handle =
        std::thread::spawn(move || run_canary_probes_with(&canary_agent, CANARY_TARGETS));

    let mut results: Vec<ProbeMetric> = handles
        .into_iter()
        .map(|h| {
            h.join().unwrap_or_else(|_| ProbeMetric {
                target: "unknown".into(),
                status: ProbeStatus::Blocked,
                latency_ms: None,
                http_status: None,
                bytes_read: 0,
                message: "Поток проверки упал".into(),
            })
        })
        .collect();

    let canaries = canary_handle.join().unwrap_or_default();
    let googlevideo = gv_handle.join().unwrap_or_else(|_| ProbeMetric {
        target: "YouTube GGC (googlevideo)".into(),
        status: ProbeStatus::Blocked,
        latency_ms: None,
        http_status: None,
        bytes_read: 0,
        message: "Поток проверки GGC упал".into(),
    });

    let geohide = results.pop().unwrap();
    let malw_link = results.pop().unwrap();
    let cloudflare = results.pop().unwrap();
    let telegram = results.pop().unwrap();
    let discord_voice = results.pop().unwrap();
    let discord = results.pop().unwrap();
    let youtube = results.pop().unwrap();

    DiagnosticsReport {
        youtube,
        googlevideo: Some(googlevideo),
        discord,
        discord_voice,
        telegram,
        twitter: None,
        cloudflare,
        malw_link: Some(malw_link),
        geohide: Some(geohide),
        canaries,
        timestamp_epoch: now_epoch(),
    }
}

pub fn pick_winner(results: &[StrategyProbeResult]) -> Option<&StrategyProbeResult> {
    results
        .iter()
        .filter(|r| r.error.is_none() && r.score > 0)
        .max_by_key(|r| r.rank_key())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_metric(target: &str, status: ProbeStatus, latency_ms: Option<u64>) -> ProbeMetric {
        ProbeMetric {
            target: target.into(),
            status,
            latency_ms,
            http_status: match status {
                ProbeStatus::Operational => Some(200),
                ProbeStatus::Degraded => Some(403),
                ProbeStatus::Blocked => None,
            },
            bytes_read: 0,
            message: String::new(),
        }
    }

    #[test]
    fn real_https_probe_reaches_cloudflare() {
        let a = agent();
        let m = probe_url(&a, "Cloudflare", "https://1.1.1.1", false);
        assert!(
            m.http_status.is_some(),
            "Expected real HTTPS response from 1.1.1.1, got: {:?}",
            m
        );
    }

    #[test]
    fn parse_report_mapping_summary_extracts_ip_and_cluster() {
        let sample = "77.34.191.40 => rostelecom-vvo4 (77.34.160.0/19)\n\nDebug Info:\nabc";
        assert_eq!(
            parse_report_mapping_summary(sample),
            Some(("77.34.191.40".into(), "rostelecom-vvo4".into()))
        );
        assert_eq!(parse_report_mapping_summary(""), None);
        assert_eq!(parse_report_mapping_summary("no arrow here"), None);
    }

    #[test]
    fn real_googlevideo_cdn_probe_responds() {
        let a = agent();
        let m = probe_googlevideo_cdn(&a);
        assert!(
            m.http_status.is_some() && m.status == ProbeStatus::Operational,
            "Expected real HTTPS response from redirector.googlevideo.com/report_mapping, got: {:?}",
            m
        );
        assert!(
            m.bytes_read > 0 && !m.message.contains("=>"),
            "Unexpected GGC probe payload: {:?}",
            m
        );
    }

    #[test]
    fn real_canary_probes_respond_over_https() {
        let a = agent();
        for &(name, url) in &[
            ("Cloudflare", "https://cp.cloudflare.com/generate_204"),
            ("Steam Store", "https://store.steampowered.com/"),
            ("Fastly", "https://www.fastly.com/"),
        ] {
            let m = probe_canary(&a, name, url);
            assert!(
                m.http_status.is_some() && m.status == ProbeStatus::Operational,
                "Expected real HTTPS transport response for canary {name} ({url}), got: {:?}",
                m
            );
        }
    }

    #[test]
    fn pick_winner_prefers_availability_then_latency() {
        let mk = |id: &str,
                  canary_regressions: u32,
                  yt: (ProbeStatus, Option<u64>),
                  dc: (ProbeStatus, Option<u64>),
                  tg: (ProbeStatus, Option<u64>)| {
            let score = yt.0.score() + dc.0.score() + tg.0.score();
            let lats: Vec<u64> = [yt.1, dc.1, tg.1].into_iter().flatten().collect();
            let avg = (!lats.is_empty()).then(|| lats.iter().sum::<u64>() / lats.len() as u64);
            StrategyProbeResult {
                strategy_id: id.into(),
                strategy_name: id.into(),
                youtube: mk_metric("yt", yt.0, yt.1),
                discord: mk_metric("dc", dc.0, dc.1),
                telegram: Some(mk_metric("tg", tg.0, tg.1)),
                twitter: None,
                canary_regressions,
                canaries: Vec::new(),
                score,
                average_ms: avg,
                error: None,
            }
        };

        let ok = |ms| (ProbeStatus::Operational, Some(ms));
        let deg = |ms| (ProbeStatus::Degraded, Some(ms));
        let blk = (ProbeStatus::Blocked, None);

        // Full availability with lowest latency beats slower full availability and partial faster ones.
        let list = vec![
            mk("partial_fast", 0, ok(40), ok(40), blk),
            mk("full_slow", 0, ok(400), ok(400), ok(400)),
            mk("full_fast", 0, ok(150), ok(150), ok(150)),
            mk("no_yt_fast", 0, blk, ok(50), ok(50)),
        ];
        assert_eq!(pick_winner(&list).unwrap().strategy_id, "full_fast");

        // Zero canary regressions beats faster candidate with 1 regression.
        let canary_pref = vec![
            mk("fast_breaks_spotify", 1, ok(50), ok(50), ok(50)),
            mk("slower_clean", 0, ok(320), ok(320), ok(320)),
        ];
        assert_eq!(
            pick_winner(&canary_pref).unwrap().strategy_id,
            "slower_clean"
        );

        // If all strategies regress canaries, least regressions wins.
        let all_regress = vec![
            mk("two_reg", 2, ok(50), ok(50), ok(50)),
            mk("one_reg", 1, ok(250), ok(250), ok(250)),
        ];
        assert_eq!(pick_winner(&all_regress).unwrap().strategy_id, "one_reg");

        // Core YT+DC working beats broken YT even when total score ties.
        let core_tie = vec![
            mk("broken_yt", 0, blk, ok(50), ok(50)),
            mk("core_ok", 0, ok(300), ok(300), blk),
        ];
        assert_eq!(pick_winner(&core_tie).unwrap().strategy_id, "core_ok");

        // Truly Operational endpoint beats two Degraded endpoints with the same score.
        let deg_tie = vec![
            mk("two_degraded", 0, deg(80), deg(80), blk),
            mk("one_ok", 0, ok(500), blk, blk),
        ];
        assert_eq!(pick_winner(&deg_tie).unwrap().strategy_id, "one_ok");
    }
}
