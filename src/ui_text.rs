use crate::ipc::StatusPayload;
use crate::probes::{DiagnosticsReport, ProbeStatus};
use crate::updater::CURRENT_VERSION;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleWarning {
    pub key: String,
    pub persistent: bool,
    pub text: String,
    pub details: Option<String>,
    pub is_error: bool,
    pub show_repair: bool,
}

pub fn external_hosts_warning_key(entries: &[String]) -> String {
    let mut sorted: Vec<&str> = entries.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    format!("external_hosts:{}", sorted.join("|"))
}

pub fn proxy_warning_key(msg: &str) -> String {
    format!("system_proxy:{}", msg.trim())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimpleStateTone {
    Muted,
    Ok,
    Warn,
    Error,
}

pub fn human_youtube_status(rep: &DiagnosticsReport) -> (ProbeStatus, &'static str, String) {
    if rep.youtube.status == ProbeStatus::Operational {
        if let Some(gv) = &rep.googlevideo {
            if gv.status != ProbeStatus::Operational {
                return (
                    ProbeStatus::Degraded,
                    "Видео может тормозить",
                    format!("Сайт: {}\nВидеосерверы: {}", rep.youtube.message, gv.message),
                );
            }
            return (
                ProbeStatus::Operational,
                "Работает",
                format!("Сайт: {}\nВидеосерверы: {}", rep.youtube.message, gv.message),
            );
        }
    }
    (
        rep.youtube.status,
        rep.youtube.status.simple_label(),
        rep.youtube.message.clone(),
    )
}

pub fn human_smart_hosts_status(
    enabled: bool,
    active: bool,
    raw: &str,
) -> (&'static str, SimpleStateTone) {
    if !enabled {
        ("Выключено", SimpleStateTone::Muted)
    } else if raw.to_lowercase().contains("ошибка") {
        ("Не удалось обновить список", SimpleStateTone::Error)
    } else if active {
        ("Включено", SimpleStateTone::Ok)
    } else {
        ("Временно недоступно", SimpleStateTone::Warn)
    }
}

pub fn human_warning_lines(st: &StatusPayload) -> Vec<SimpleWarning> {
    let mut out = Vec::new();
    if st.daemon_version != CURRENT_VERSION {
        let details = if st.daemon_version.is_empty() {
            format!("Требуется версия фоновой службы {CURRENT_VERSION}.")
        } else {
            format!("Служба: v{}, окно: v{CURRENT_VERSION}.", st.daemon_version)
        };
        out.push(SimpleWarning {
            key: format!("daemon_outdated:{}", st.daemon_version),
            persistent: false,
            text: "Фоновая часть программы ещё не обновилась. Закройте программу через значок рядом с часами («Выход») и откройте её заново.".into(),
            details: Some(details),
            is_error: false,
            show_repair: false,
        });
    }
    if !st.elevated {
        out.push(SimpleWarning {
            key: "no_elevation".into(),
            persistent: false,
            text: "Нужны права администратора, чтобы программа могла работать с сетью. Закройте её и запустите правой кнопкой → «Запуск от имени администратора».".into(),
            details: None,
            is_error: true,
            show_repair: false,
        });
    }
    if st.running && !st.windivert_running {
        out.push(SimpleWarning {
            key: "windivert_down".into(),
            persistent: false,
            text: "Системный компонент для работы с сетью остановился.".into(),
            details: None,
            is_error: true,
            show_repair: true,
        });
    }
    if let Some(err) = &st.last_error {
        let lower = err.to_lowercase();
        let text = if lower.contains("windivert")
            || lower.contains("отказано")
            || lower.contains("access")
        {
            "Не удалось запустить защиту. Попробуйте нажать «Исправить» или перезапустить программу от имени администратора."
        } else {
            "Во время работы произошла ошибка. Нажмите «Исправить» или перезапустите защиту."
        };
        out.push(SimpleWarning {
            key: format!("last_error:{err}"),
            persistent: false,
            text: text.into(),
            details: Some(err.clone()),
            is_error: true,
            show_repair: true,
        });
    }
    if !st.external_hosts_warnings.is_empty() {
        let preview: Vec<&str> = st
            .external_hosts_warnings
            .iter()
            .take(5)
            .map(String::as_str)
            .collect();
        let extra = st.external_hosts_warnings.len().saturating_sub(5);
        let summary = if extra > 0 {
            format!("{} (+ ещё {})", preview.join(", "), extra)
        } else {
            preview.join(", ")
        };
        out.push(SimpleWarning {
            key: external_hosts_warning_key(&st.external_hosts_warnings),
            persistent: true,
            text: "Другая программа или ручные настройки Windows могут мешать работе некоторых сервисов (например, Spotify или Steam).".into(),
            details: Some(summary),
            is_error: false,
            show_repair: false,
        });
    }
    if let Some(proxy_warn) = &st.system_proxy_warning {
        out.push(SimpleWarning {
            key: proxy_warning_key(proxy_warn),
            persistent: true,
            text: "В Windows включён прокси-сервер — из-за него ускорение YouTube может не работать. Если используете прокси или VPN, попробуйте отключить его для YouTube.".into(),
            details: Some(proxy_warn.clone()),
            is_error: false,
            show_repair: false,
        });
    }
    out
}

pub fn human_toast(msg: &str, is_err: bool) -> String {
    if !is_err {
        return match msg {
            "Обход запущен" => "Защита включена".into(),
            "Обход остановлен" => "Защита выключена".into(),
            "Обход перезапущен" => "Защита перезапущена".into(),
            "Запрошена остановка автоподбора..." => "Останавливаем подбор...".into(),
            "Рабочая стратегия не найдена" => {
                "Не удалось подобрать рабочий вариант. Проверьте интернет и попробуйте снова.".into()
            }
            "Автозапуск Windows включён" => "Запуск вместе с Windows включён".into(),
            "Автозапуск Windows выключен" => "Запуск вместе с Windows выключен".into(),
            "Скачивание обновления zapret-lite..." => "Скачиваем обновление...".into(),
            m if m.starts_with("Стратегия переключена:") => "Вариант применён".into(),
            m if m.starts_with("Лучшая стратегия:") || m.starts_with("Автоподбор применил:") => {
                "Готово! Найден лучший рабочий вариант.".into()
            }
            m if m.starts_with("Установлена актуальная версия") => {
                "Установлена последняя версия".into()
            }
            m if m.contains("WinDivert") => "Работа с сетью восстановлена".into(),
            other => other.to_string(),
        };
    }

    let lower = msg.to_lowercase();
    if lower.contains("недоступна") && lower.contains("zapret-lite-svc") {
        "Фоновая часть программы не отвечает. Закройте и снова откройте программу от имени администратора.".into()
    } else if lower.contains("windivert") {
        "Не удалось восстановить работу с сетью. Перезапустите программу от имени администратора.".into()
    } else {
        msg.to_string()
    }
}

pub fn build_support_report(
    status: Option<&StatusPayload>,
    probe: Option<&DiagnosticsReport>,
    logs: &[String],
) -> String {
    let mut out = String::new();
    out.push_str(&format!("zapret-lite v{CURRENT_VERSION}\n"));
    if let Some(st) = status {
        out.push_str(&format!(
            "Состояние: {} | Права администратора: {} | Драйвер: {}\n",
            if st.running { "включено" } else { "выключено" },
            if st.elevated { "да" } else { "нет" },
            if st.windivert_running {
                "активен"
            } else {
                "не активен"
            },
        ));
        out.push_str(&format!(
            "Стратегия: {} ({}) | Режим: {} | Программы: {}\n",
            st.strategy_id,
            st.engine,
            st.settings.split_tunnel_mode.short_label(),
            st.settings.app_split_mode.label(),
        ));
        if let Some(err) = &st.last_error {
            out.push_str(&format!("Последняя ошибка: {err}\n"));
        }
    } else {
        out.push_str("Состояние: служба не подключена\n");
    }
    if let Some(rep) = probe {
        out.push_str(&format!(
            "Проверка: YouTube={} | Discord={} | Telegram={}\n",
            rep.youtube.status.simple_label(),
            rep.discord.status.simple_label(),
            rep.telegram.status.simple_label(),
        ));
    }
    if !logs.is_empty() {
        out.push_str("\nПоследние записи журнала:\n");
        let start = logs.len().saturating_sub(30);
        for line in &logs[start..] {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::probes::ProbeMetric;

    fn sample_metric(target: &str, status: ProbeStatus, message: &str) -> ProbeMetric {
        ProbeMetric {
            target: target.into(),
            status,
            latency_ms: Some(120),
            http_status: Some(200),
            bytes_read: 4096,
            message: message.into(),
        }
    }

    #[test]
    fn simple_mode_helpers_hide_jargon_and_flag_video_throttle() {
        let rep = DiagnosticsReport {
            youtube: sample_metric("YouTube", ProbeStatus::Operational, "HTTP 200"),
            googlevideo: Some(sample_metric(
                "YouTube GGC",
                ProbeStatus::Degraded,
                "stalled",
            )),
            discord: sample_metric("Discord", ProbeStatus::Operational, "OK"),
            discord_voice: sample_metric("Voice", ProbeStatus::Operational, "OK"),
            telegram: sample_metric("Telegram", ProbeStatus::Blocked, "timeout"),
            twitter: None,
            cloudflare: sample_metric("Cloudflare", ProbeStatus::Operational, "OK"),
            malw_link: None,
            geohide: None,
            canaries: Vec::new(),
            timestamp_epoch: 0,
        };
        let (yt_st, yt_text, yt_tip) = human_youtube_status(&rep);
        assert_eq!(yt_st, ProbeStatus::Degraded);
        assert_eq!(yt_text, "Видео может тормозить");
        assert!(yt_tip.contains("stalled"));

        assert_eq!(human_toast("Обход запущен", false), "Защита включена");
        assert_eq!(
            human_toast("Лучшая стратегия: flowseal-alt (8/8, ср. 180 мс)", false),
            "Готово! Найден лучший рабочий вариант."
        );
        assert!(!human_toast("Стратегия переключена: flowseal-alt11", false).contains("flowseal"));
        assert!(human_toast("Служба zapret-lite-svc недоступна: err", true)
            .contains("от имени администратора"));
        assert_eq!(
            human_toast("Драйвер WinDivert успешно переустановлен", false),
            "Работа с сетью восстановлена"
        );

        let st = StatusPayload {
            running: true,
            pid: Some(1234),
            engine: "winws".into(),
            strategy_id: "flowseal-alt".into(),
            uptime_secs: 60,
            engine_ws_mb: 10.0,
            engine_priv_mb: 8.0,
            daemon_ws_mb: 5.0,
            daemon_priv_mb: 4.0,
            settings: Settings::default(),
            autostart_enabled: false,
            elevated: false,
            windivert_running: false,
            last_error: Some("WinDivert error 5".into()),
            last_probe: Some(rep.clone()),
            watchdog_status: "OK".into(),
            spotify_rpc_status: String::new(),
            smart_hosts_active: false,
            smart_hosts_status: "Ошибка hosts".into(),
            youtube_throttle_status: String::new(),
            external_hosts_warnings: vec!["1.2.3.4 spotify.com".into()],
            system_proxy_warning: Some("proxy enabled".into()),
            app_split_active: false,
            app_split_status: String::new(),
            auto_tune_running: false,
            auto_tune_done: 0,
            auto_tune_total: 0,
            auto_tune_current: None,
            app_root: r"C:\Program Files\zapret-lite".into(),
            strategies_count: 105,
            daemon_version: CURRENT_VERSION.to_string(),
        };
        let warnings = human_warning_lines(&st);
        assert_eq!(warnings.len(), 5);
        for w in &warnings {
            assert!(!w.text.contains("WinDivert"), "jargon leaked: {}", w.text);
            assert!(!w.text.contains("UAC"), "jargon leaked: {}", w.text);
            assert!(!w.text.contains("hosts"), "jargon leaked: {}", w.text);
            assert!(!w.text.contains("127.0.0.2"), "jargon leaked: {}", w.text);
        }
        assert!(warnings.iter().any(|w| w.show_repair));
        assert!(warnings
            .iter()
            .any(|w| w.key.starts_with("external_hosts:") && w.persistent));
        assert!(warnings
            .iter()
            .any(|w| w.key.starts_with("system_proxy:") && w.persistent));
        assert!(warnings
            .iter()
            .any(|w| w.key == "no_elevation" && !w.persistent));
        assert_ne!(
            external_hosts_warning_key(&["1.2.3.4 a.com".into()]),
            external_hosts_warning_key(&["1.2.3.4 a.com".into(), "5.6.7.8 b.com".into()])
        );
        assert_eq!(
            external_hosts_warning_key(&["b.com".into(), "a.com".into()]),
            external_hosts_warning_key(&["a.com".into(), "b.com".into()])
        );

        let mut old_daemon = st.clone();
        old_daemon.daemon_version.clear();
        let old_warnings = human_warning_lines(&old_daemon);
        assert_eq!(old_warnings.len(), 6);
        assert!(old_warnings[0].text.contains("Фоновая часть программы"));

        assert_eq!(
            human_smart_hosts_status(true, false, &st.smart_hosts_status),
            ("Не удалось обновить список", SimpleStateTone::Error)
        );
        assert_eq!(
            human_smart_hosts_status(false, true, "Активен"),
            ("Выключено", SimpleStateTone::Muted)
        );
        assert_eq!(
            human_smart_hosts_status(true, true, "Активен"),
            ("Включено", SimpleStateTone::Ok)
        );

        let report = build_support_report(Some(&st), Some(&rep), &["line 1".into()]);
        assert!(report.contains(&format!("v{CURRENT_VERSION}")));
        assert!(report.contains("YouTube=Работает"));
        assert!(report.contains("Telegram=Не открывается"));
        assert!(report.contains("line 1"));
    }
}
