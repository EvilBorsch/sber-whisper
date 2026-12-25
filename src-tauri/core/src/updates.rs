use std::time::{Duration, SystemTime};

const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const QUIET_AFTER_DICTATION: Duration = Duration::from_secs(5 * 60);

// Обстановка, в которой решаем, можно ли перезапустить приложение незаметно для пользователя.
#[derive(Debug, Clone, Copy)]
pub struct InstallMoment {
    pub auto_update: bool,
    pub dictation_active: bool,
    pub settings_open: bool,
    pub last_dictation: Option<SystemTime>,
}

impl InstallMoment {
    pub fn is_quiet(&self, now: SystemTime) -> bool {
        self.auto_update
            && !self.dictation_active
            && !self.settings_open
            && self
                .last_dictation
                .is_none_or(|at| elapsed(at, now) >= QUIET_AFTER_DICTATION)
    }
}

pub fn is_check_due(last_check: Option<SystemTime>, now: SystemTime) -> bool {
    last_check.is_none_or(|at| elapsed(at, now) >= CHECK_INTERVAL)
}

// Системные часы могли перевести назад: считаем, что срок прошёл, иначе ждали бы неизвестно сколько.
fn elapsed(since: SystemTime, now: SystemTime) -> Duration {
    now.duration_since(since).unwrap_or(Duration::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloaded_update_waits_for_a_pause_in_work() {
        let now = SystemTime::now();
        let quiet = InstallMoment {
            auto_update: true,
            dictation_active: false,
            settings_open: false,
            last_dictation: None,
        };
        assert!(quiet.is_quiet(now));

        let minutes_ago = |m: u64| Some(now - Duration::from_secs(m * 60));
        let cases = [
            (
                "dictating right now",
                InstallMoment {
                    dictation_active: true,
                    ..quiet
                },
                false,
            ),
            (
                "settings are open",
                InstallMoment {
                    settings_open: true,
                    ..quiet
                },
                false,
            ),
            (
                "auto update is off",
                InstallMoment {
                    auto_update: false,
                    ..quiet
                },
                false,
            ),
            (
                "dictated a minute ago",
                InstallMoment {
                    last_dictation: minutes_ago(1),
                    ..quiet
                },
                false,
            ),
            (
                "dictated ten minutes ago",
                InstallMoment {
                    last_dictation: minutes_ago(10),
                    ..quiet
                },
                true,
            ),
        ];
        for (name, moment, expected) in cases {
            assert_eq!(moment.is_quiet(now), expected, "{name}");
        }
    }

    #[test]
    fn checks_on_launch_then_every_six_hours_even_after_a_clock_change() {
        let now = SystemTime::now();
        let hours = |h: u64| Duration::from_secs(h * 60 * 60);
        assert!(is_check_due(None, now));
        assert!(!is_check_due(Some(now - hours(5)), now));
        assert!(is_check_due(Some(now - hours(6)), now));
        assert!(is_check_due(Some(now + hours(48)), now));
    }
}
