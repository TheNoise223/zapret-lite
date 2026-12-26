use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEEP_TARGET_BYTES: u64 = 48 * 1024;
const DEEP_PASS_BYTES: u64 = 32 * 1024;
const DEEP_DEADLINE: Duration = Duration::from_secs(10);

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
            Self::Degraded => "Медленно/обрыв",
            Self::Blocked => "Недоступно",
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
    pub discord: ProbeMetric,
    pub discord_voice: ProbeMetric,
    pub telegram: ProbeMetric,
    pub twitter: ProbeMetric,
    pub cloudflare: ProbeMetric,
    #[serde(default)]
    pub malw_link: Option<ProbeMetric>,
    #[serde(default)]
    pub geohide: Option<ProbeMetric>,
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

    /// Higher tuple is better: core (YT+DC) availability, total availability (YT+DC+TG+X),
    /// count of truly Operational endpoints, then lowest average latency.
    pub fn rank_key(&self) -> (u32, u32, u32, std::cmp::Reverse<u64>) {
        (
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
                    format!("Обрыв/зависание тела после {bytes_read} байт ({total_ms} мс)"),
                )
            } else if http_ok {
                if deep_body {
                    (
                        ProbeStatus::Operational,
                        format!("OK ({total_ms} мс, прочитано {bytes_read} байт)"),
                    )
                } else {
                    (ProbeStatus::Operational, format!("OK ({elapsed_ms} мс)"))
                }
            } else {
                (
                    ProbeStatus::Degraded,
                    format!("HTTP {code} ({elapsed_ms} мс)"),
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
            status: if (200..500).contains(&code) && name == "Discord Voice" {
                ProbeStatus::Degraded
            } else {
                ProbeStatus::Degraded
            },
            latency_ms: Some(elapsed_ms),
            http_status: Some(code),
            bytes_read: 0,
            message: format!("HTTP {code} ({elapsed_ms} мс)"),
        },
        Err(e) => ProbeMetric {
            target: name.to_string(),
            status: ProbeStatus::Blocked,
            latency_ms: None,
            http_status: None,
            bytes_read: 0,
            message: format!("Ошибка TCP/TLS/DPI: {e}"),
        },
    }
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

/// Probes YouTube (deep 48 KB), Discord Gateway, Telegram Web, and X in parallel
/// for scoring auto-tune candidates on availability + latency.
pub fn run_strategy_probe() -> (ProbeMetric, ProbeMetric, ProbeMetric, ProbeMetric) {
    let a = agent();
    let specs: [(&str, &str, bool); 4] = [
        ("YouTube (deep 48 KB)", "https://www.youtube.com/", true),
        ("Discord Gateway", "https://discord.com/api/v10/gateway", false),
        ("Telegram Web", "https://web.telegram.org", false),
        ("X (Twitter)", "https://x.com", false),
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

    let twitter = results.pop().unwrap();
    let telegram = results.pop().unwrap();
    let discord = results.pop().unwrap();
    let youtube = results.pop().unwrap();
    (youtube, discord, telegram, twitter)
}

pub fn run_full_diagnostics() -> DiagnosticsReport {
    let a = agent();
    let specs: [(&str, &str, bool); 8] = [
        ("YouTube (deep 48 KB)", "https://www.youtube.com/", true),
        ("Discord Gateway", "https://discord.com/api/v10/gateway", false),
        ("Discord Voice", "https://discord.com/api/v10/voice/regions", false),
        ("Telegram Web", "https://web.telegram.org", false),
        ("X (Twitter)", "https://x.com", false),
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

    let geohide = results.pop().unwrap();
    let malw_link = results.pop().unwrap();
    let cloudflare = results.pop().unwrap();
    let twitter = results.pop().unwrap();
    let telegram = results.pop().unwrap();
    let discord_voice = results.pop().unwrap();
    let discord = results.pop().unwrap();
    let youtube = results.pop().unwrap();

    DiagnosticsReport {
        youtube,
        discord,
        discord_voice,
        telegram,
        twitter,
        cloudflare,
        malw_link: Some(malw_link),
        geohide: Some(geohide),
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
    fn pick_winner_prefers_availability_then_latency() {
        let mk = |id: &str,
                  yt: (ProbeStatus, Option<u64>),
                  dc: (ProbeStatus, Option<u64>),
                  tg: (ProbeStatus, Option<u64>),
                  tw: (ProbeStatus, Option<u64>)| {
            let score = yt.0.score() + dc.0.score() + tg.0.score() + tw.0.score();
            let lats: Vec<u64> = [yt.1, dc.1, tg.1, tw.1].into_iter().flatten().collect();
            let avg = (!lats.is_empty()).then(|| lats.iter().sum::<u64>() / lats.len() as u64);
            StrategyProbeResult {
                strategy_id: id.into(),
                strategy_name: id.into(),
                youtube: mk_metric("yt", yt.0, yt.1),
                discord: mk_metric("dc", dc.0, dc.1),
                telegram: Some(mk_metric("tg", tg.0, tg.1)),
                twitter: Some(mk_metric("x", tw.0, tw.1)),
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
            mk("partial_fast", ok(40), ok(40), ok(40), blk),
            mk("full_slow", ok(400), ok(400), ok(400), ok(400)),
            mk("full_fast", ok(150), ok(150), ok(150), ok(150)),
            mk("no_yt_fast", blk, ok(50), ok(50), ok(50)),
        ];
        assert_eq!(pick_winner(&list).unwrap().strategy_id, "full_fast");

        // Core YT+DC working beats broken YT even when total score ties.
        let core_tie = vec![
            mk("broken_yt", blk, ok(50), ok(50), ok(50)),
            mk("core_ok", ok(300), ok(300), ok(300), blk),
        ];
        assert_eq!(pick_winner(&core_tie).unwrap().strategy_id, "core_ok");

        // Truly Operational endpoint beats two Degraded endpoints with the same score.
        let deg_tie = vec![
            mk("two_degraded", deg(80), deg(80), blk, blk),
            mk("one_ok", ok(500), blk, blk, blk),
        ];
        assert_eq!(pick_winner(&deg_tie).unwrap().strategy_id, "one_ok");
    }
}
