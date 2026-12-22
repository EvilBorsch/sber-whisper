use serde::{Deserialize, Serialize};

const DEFAULT_BADGE_SIZE: i32 = 44;
const INPUT_GAP: i32 = 6;
const CARET_GAP: i32 = 8;
const MONITOR_MARGIN: i32 = 8;
const MIN_INPUT_WIDTH: i32 = 24;
const MIN_INPUT_HEIGHT: i32 = 12;
const MIN_CARET_HEIGHT: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusedInput {
    pub rect: ScreenRect,
    #[serde(default)]
    pub caret: Option<ScreenRect>,
    pub app_name: String,
    pub pid: u32,
    pub is_editable: bool,
    pub is_password: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerDecision {
    Show { x: i32, y: i32, app_name: String },
    Hide,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FocusKey {
    pid: u32,
    app_name: String,
    // Квантизация координат на 8px не сбрасывает dismiss из-за дрожания вёрстки на пару пикселей.
    x_bucket: i32,
    y_bucket: i32,
    w_bucket: i32,
    h_bucket: i32,
}

impl FocusKey {
    fn from_input(input: &FocusedInput, scale: f64) -> Self {
        let bucket = (8.0 * scale).round().max(1.0) as i32;
        Self {
            pid: input.pid,
            app_name: normalize_app_name(&input.app_name),
            x_bucket: input.rect.x / bucket,
            y_bucket: input.rect.y / bucket,
            w_bucket: input.rect.width / bucket,
            h_bucket: input.rect.height / bucket,
        }
    }
}

pub struct InputTriggerController {
    self_pid: u32,
    badge_size: i32,
    enabled: bool,
    ignored_apps: Vec<String>,
    last_target: Option<FocusKey>,
    dismissed_target: Option<FocusKey>,
    last_shown: Option<(i32, i32, String)>,
}

impl InputTriggerController {
    pub fn new(self_pid: u32) -> Self {
        Self {
            self_pid,
            badge_size: DEFAULT_BADGE_SIZE,
            enabled: true,
            ignored_apps: Vec::new(),
            last_target: None,
            dismissed_target: None,
            last_shown: None,
        }
    }

    pub fn with_badge_size(mut self, badge_size: i32) -> Self {
        self.badge_size = badge_size.max(16);
        self
    }

    pub fn update_config(&mut self, enabled: bool, ignored_apps: &[String]) {
        self.enabled = enabled;
        self.ignored_apps = ignored_apps
            .iter()
            .map(|s| normalize_app_name(s))
            .filter(|s| !s.is_empty())
            .collect();
        if !enabled {
            self.last_target = None;
            self.dismissed_target = None;
            self.last_shown = None;
        }
    }

    pub fn dismiss_current(&mut self) {
        if let Some(target) = self.last_target.clone() {
            self.dismissed_target = Some(target);
        }
        self.last_shown = None;
    }

    pub fn evaluate(
        &mut self,
        input: Option<&FocusedInput>,
        monitor: Option<MonitorBounds>,
        dictation_active: bool,
    ) -> TriggerDecision {
        self.evaluate_with_scale(input, monitor, dictation_active, 1.0)
    }

    pub fn evaluate_with_scale(
        &mut self,
        input: Option<&FocusedInput>,
        monitor: Option<MonitorBounds>,
        dictation_active: bool,
        scale: f64,
    ) -> TriggerDecision {
        if !self.enabled {
            self.last_shown = None;
            return TriggerDecision::Hide;
        }

        // Во время диктовки держим кнопку на месте, чтобы она работала как кнопка Stop.
        if dictation_active {
            if let Some((x, y, app_name)) = self.last_shown.clone() {
                return TriggerDecision::Show { x, y, app_name };
            }
            return TriggerDecision::Hide;
        }

        let Some(input) = input else {
            self.last_target = None;
            self.dismissed_target = None;
            self.last_shown = None;
            return TriggerDecision::Hide;
        };

        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let min_width = (MIN_INPUT_WIDTH as f64 * scale).round() as i32;
        let min_height = (MIN_INPUT_HEIGHT as f64 * scale).round() as i32;

        if !input.is_editable
            || input.is_password
            || input.pid == self.self_pid
            || input.rect.width < min_width
            || input.rect.height < min_height
            || self.is_app_ignored(&input.app_name)
        {
            self.last_target = None;
            self.dismissed_target = None;
            self.last_shown = None;
            return TriggerDecision::Hide;
        }

        let key = FocusKey::from_input(input, scale);

        // Переход на другое поле ввода снимает предыдущий dismiss.
        if self.dismissed_target.as_ref() != Some(&key) {
            self.dismissed_target = None;
        }

        self.last_target = Some(key.clone());

        if self.dismissed_target.as_ref() == Some(&key) {
            self.last_shown = None;
            return TriggerDecision::Hide;
        }

        let badge_size = (self.badge_size as f64 * scale).round() as i32;
        let gap = (INPUT_GAP as f64 * scale).round() as i32;
        let caret_gap = (CARET_GAP as f64 * scale).round() as i32;
        let margin = (MONITOR_MARGIN as f64 * scale).round() as i32;
        let min_caret_height = (MIN_CARET_HEIGHT as f64 * scale).round() as i32;

        // Если ОС отдала позицию текстовой каретки, ставим иконку прямо рядом с ней.
        let valid_caret = input
            .caret
            .filter(|c| is_caret_usable(*c, input.rect, min_caret_height, scale));
        let (x, y) = if let Some(caret) = valid_caret {
            compute_caret_badge_position(caret, monitor, badge_size, caret_gap, margin)
        } else {
            compute_badge_position(input.rect, monitor, badge_size, gap, margin)
        };
        self.last_shown = Some((x, y, input.app_name.clone()));
        TriggerDecision::Show {
            x,
            y,
            app_name: input.app_name.clone(),
        }
    }

    fn is_app_ignored(&self, app_name: &str) -> bool {
        let normalized = normalize_app_name(app_name);
        if normalized.is_empty() {
            return false;
        }
        self.ignored_apps.iter().any(|ignored| ignored == &normalized)
    }
}

fn normalize_app_name(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    trimmed
        .strip_suffix(".exe")
        .or_else(|| trimmed.strip_suffix(".app"))
        .unwrap_or(&trimmed)
        .to_string()
}

// Оценивает позицию каретки в однострочном поле по тексту до курсора,
// когда ОС не отдаёт прямоугольник каретки (например, адресная строка Chrome).
pub fn estimate_single_line_caret_rect(
    input_rect: ScreenRect,
    text_before_caret: &str,
    scale: f64,
) -> Option<ScreenRect> {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let max_single_line_h = (64.0 * scale).round() as i32;
    let min_w = (40.0 * scale).round() as i32;
    if input_rect.height <= 0 || input_rect.height > max_single_line_h || input_rect.width < min_w {
        return None;
    }

    let current_line = text_before_caret
        .rsplit(['\n', '\r'])
        .next()
        .unwrap_or("");
    let font_px = (input_rect.height as f64 * 0.56).clamp(12.0 * scale, 20.0 * scale);
    let text_width: f64 = current_line
        .chars()
        .map(|c| {
            let factor = if matches!(
                c,
                ' ' | '.'
                    | ','
                    | ':'
                    | ';'
                    | '!'
                    | '|'
                    | 'i'
                    | 'l'
                    | 'I'
                    | '1'
                    | 't'
                    | 'f'
                    | 'r'
                    | 'j'
                    | '/'
                    | '\\'
                    | '-'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '\''
                    | '`'
            ) {
                0.34
            } else if matches!(
                c,
                'm' | 'w'
                    | 'M'
                    | 'W'
                    | 'ж'
                    | 'Ж'
                    | 'ш'
                    | 'Ш'
                    | 'щ'
                    | 'Щ'
                    | 'ю'
                    | 'Ю'
                    | 'ф'
                    | 'Ф'
                    | 'ы'
                    | 'Ы'
                    | '@'
                    | '%'
                    | '#'
                    | '—'
            ) || (c as u32) >= 0x2E80
            {
                0.78
            } else if c.is_uppercase() || c.is_ascii_digit() {
                0.62
            } else {
                0.56
            };
            font_px * factor
        })
        .sum();

    let left_inset = (6.0 * scale).round() as i32;
    let right_margin = (4.0 * scale).round() as i32;
    let max_x = (input_rect.x + input_rect.width - right_margin).max(input_rect.x);
    let caret_x = (input_rect.x + left_inset + text_width.round() as i32).clamp(input_rect.x, max_x);

    Some(ScreenRect {
        x: caret_x,
        y: input_rect.y,
        width: 2,
        height: input_rect.height.max((20.0 * scale).round() as i32),
    })
}

fn is_caret_usable(caret: ScreenRect, input_rect: ScreenRect, min_height: i32, scale: f64) -> bool {
    if caret.height < min_height || caret.width < 0 {
        return false;
    }
    // Отбрасываем мусорные нулевые координаты (0,0) и каретку, ушедшую далеко за пределы поля.
    if caret.x == 0 && caret.y == 0 && (input_rect.x > 64 || input_rect.y > 64) {
        return false;
    }
    let pad = (48.0 * scale).round() as i32;
    let in_x = caret.x >= input_rect.x - pad && caret.x <= input_rect.x + input_rect.width + pad;
    let in_y = caret.y >= input_rect.y - pad && caret.y <= input_rect.y + input_rect.height + pad;
    in_x && in_y
}

fn compute_caret_badge_position(
    caret: ScreenRect,
    monitor: Option<MonitorBounds>,
    badge_size: i32,
    gap: i32,
    margin: i32,
) -> (i32, i32) {
    let right_x = caret.x + caret.width.max(1) + gap;
    let center_y = caret.y + (caret.height - badge_size) / 2;

    let Some(mon) = monitor else {
        return (right_x, center_y);
    };

    let min_x = mon.x + margin;
    let max_x = (mon.x + mon.width - badge_size - margin).max(min_x);
    let min_y = mon.y + margin;
    let max_y = (mon.y + mon.height - badge_size - margin).max(min_y);

    let x = if right_x <= max_x {
        right_x
    } else {
        caret.x - badge_size - gap
    };

    (x.clamp(min_x, max_x), center_y.clamp(min_y, max_y))
}

fn compute_badge_position(
    rect: ScreenRect,
    monitor: Option<MonitorBounds>,
    badge_size: i32,
    gap: i32,
    margin: i32,
) -> (i32, i32) {
    let right_x = rect.x + rect.width + gap;
    let center_y = rect.y + (rect.height - badge_size) / 2;

    let Some(mon) = monitor else {
        return (right_x, center_y);
    };

    let min_x = mon.x + margin;
    let max_x = (mon.x + mon.width - badge_size - margin).max(min_x);
    let min_y = mon.y + margin;
    let max_y = (mon.y + mon.height - badge_size - margin).max(min_y);

    let x = if right_x <= max_x {
        right_x
    } else {
        let left_x = rect.x - badge_size - gap;
        if left_x >= min_x {
            left_x
        } else {
            // Если поле растянуто на всю ширину экрана, прижимаем кнопку внутрь его правого края.
            rect.x + rect.width - badge_size - gap
        }
    };

    (x.clamp(min_x, max_x), center_y.clamp(min_y, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_input() -> FocusedInput {
        FocusedInput {
            rect: ScreenRect {
                x: 200,
                y: 300,
                width: 400,
                height: 36,
            },
            caret: None,
            app_name: "Chrome.exe".to_string(),
            pid: 4242,
            is_editable: true,
            is_password: false,
        }
    }

    fn hd_monitor() -> MonitorBounds {
        MonitorBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        }
    }

    #[test]
    fn places_badge_beside_right_edge_vertically_centered() {
        let mut ctrl = InputTriggerController::new(1000);
        let input = sample_input();

        let decision = ctrl.evaluate(Some(&input), Some(hd_monitor()), false);
        assert_eq!(
            decision,
            TriggerDecision::Show {
                x: 606, // 200 + 400 + 6
                y: 296, // 300 + (36 - 44) / 2
                app_name: "Chrome.exe".to_string(),
            }
        );
    }

    #[test]
    fn estimates_caret_near_text_in_wide_single_line_input() {
        let omnibox = ScreenRect {
            x: 284,
            y: 49,
            width: 1141,
            height: 24,
        };

        let empty_caret = estimate_single_line_caret_rect(omnibox, "", 1.0).unwrap();
        assert_eq!(empty_caret.x, 290);
        assert_eq!(empty_caret.y, 49);

        let short_caret = estimate_single_line_caret_rect(omnibox, "фывфыв", 1.0).unwrap();
        assert!(
            short_caret.x > 330 && short_caret.x < 370,
            "unexpected short caret x={}",
            short_caret.x
        );

        let long_url = "https://example.com/".repeat(20);
        let clamped_caret = estimate_single_line_caret_rect(omnibox, &long_url, 1.0).unwrap();
        assert_eq!(clamped_caret.x, 284 + 1141 - 4);

        let tall_editor = ScreenRect {
            x: 100,
            y: 100,
            width: 900,
            height: 300,
        };
        assert!(estimate_single_line_caret_rect(tall_editor, "hello", 1.0).is_none());
    }

    #[test]
    fn filters_password_non_editable_self_pid_and_tiny_rects() {
        let mut ctrl = InputTriggerController::new(4242);
        let mon = Some(hd_monitor());

        // Собственный PID
        assert_eq!(
            ctrl.evaluate(Some(&sample_input()), mon, false),
            TriggerDecision::Hide
        );

        let mut ctrl = InputTriggerController::new(1000);

        let mut pwd = sample_input();
        pwd.is_password = true;
        assert_eq!(ctrl.evaluate(Some(&pwd), mon, false), TriggerDecision::Hide);

        let mut ro = sample_input();
        ro.is_editable = false;
        assert_eq!(ctrl.evaluate(Some(&ro), mon, false), TriggerDecision::Hide);

        let mut tiny = sample_input();
        tiny.rect.width = 20;
        assert_eq!(
            ctrl.evaluate(Some(&tiny), mon, false),
            TriggerDecision::Hide
        );

        let mut thin = sample_input();
        thin.rect.height = 10;
        assert_eq!(
            ctrl.evaluate(Some(&thin), mon, false),
            TriggerDecision::Hide
        );
    }

    #[test]
    fn filters_ignored_apps_case_insensitively_and_without_extension() {
        let mut ctrl = InputTriggerController::new(1000);
        ctrl.update_config(true, &["1Password".to_string(), "chrome".to_string()]);

        let input = sample_input(); // "Chrome.exe"
        assert_eq!(
            ctrl.evaluate(Some(&input), Some(hd_monitor()), false),
            TriggerDecision::Hide
        );

        let mut notes = sample_input();
        notes.app_name = "Notes.app".to_string();
        assert!(matches!(
            ctrl.evaluate(Some(&notes), Some(hd_monitor()), false),
            TriggerDecision::Show { .. }
        ));
    }

    #[test]
    fn flips_to_left_edge_near_right_monitor_boundary_and_clamps_to_work_area() {
        let mut ctrl = InputTriggerController::new(1000);
        let mon = Some(hd_monitor());

        // Поле у правого края монитора (x=1500, w=400 -> right=1900)
        let mut near_right = sample_input();
        near_right.rect = ScreenRect {
            x: 1500,
            y: 4,
            width: 400,
            height: 30,
        };

        let decision = ctrl.evaluate(Some(&near_right), mon, false);
        assert_eq!(
            decision,
            TriggerDecision::Show {
                x: 1450, // 1500 - 44 - 6
                y: 8,    // clamped to MONITOR_MARGIN
                app_name: "Chrome.exe".to_string(),
            }
        );

        // Полноэкранный редактор на всю ширину: не влезает ни справа, ни слева — уходит внутрь правого края.
        let mut fullscreen = sample_input();
        fullscreen.rect = ScreenRect {
            x: 0,
            y: 1020,
            width: 1920,
            height: 40,
        };
        let decision = ctrl.evaluate(Some(&fullscreen), mon, false);
        assert_eq!(
            decision,
            TriggerDecision::Show {
                x: 1868, // clamped to 1920 - 44 - 8
                y: 988,  // clamped to 1040 - 44 - 8
                app_name: "Chrome.exe".to_string(),
            }
        );
    }

    #[test]
    fn dismiss_hides_until_focus_moves_to_different_input() {
        let mut ctrl = InputTriggerController::new(1000);
        let mon = Some(hd_monitor());
        let first = sample_input();

        assert!(matches!(
            ctrl.evaluate(Some(&first), mon, false),
            TriggerDecision::Show { .. }
        ));

        ctrl.dismiss_current();
        assert_eq!(
            ctrl.evaluate(Some(&first), mon, false),
            TriggerDecision::Hide
        );

        // Переход на другое поле возвращает триггер.
        let mut second = sample_input();
        second.rect.y = 480;
        assert!(matches!(
            ctrl.evaluate(Some(&second), mon, false),
            TriggerDecision::Show { .. }
        ));
    }

    #[test]
    fn suppresses_only_during_active_dictation_and_stays_visible_while_focused() {
        let mut ctrl = InputTriggerController::new(1000);
        let mon = Some(hd_monitor());
        let input = sample_input();

        // Если диктовку запустили хоткеем без показанного триггера — кнопка не появляется.
        assert_eq!(
            ctrl.evaluate(Some(&input), mon, true),
            TriggerDecision::Hide
        );

        // Пока фокус в поле ввода, иконка остаётся видимой как мягкое напоминание о диктовке.
        let shown = ctrl.evaluate(Some(&input), mon, false);
        assert!(matches!(shown, TriggerDecision::Show { .. }));

        // После старта диктовки кнопка остаётся на месте (заморожена), чтобы превратиться в Stop.
        assert_eq!(ctrl.evaluate(None, mon, true), shown);

        // Потеря фокуса после окончания диктовки скрывает иконку.
        assert_eq!(ctrl.evaluate(None, mon, false), TriggerDecision::Hide);
    }

    #[test]
    fn handles_secondary_monitor_with_negative_coordinates() {
        let mut ctrl = InputTriggerController::new(1000);
        let left_mon = MonitorBounds {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let mut input = sample_input();
        input.rect = ScreenRect {
            x: -500,
            y: 400,
            width: 300,
            height: 40,
        };

        let decision = ctrl.evaluate(Some(&input), Some(left_mon), false);
        assert_eq!(
            decision,
            TriggerDecision::Show {
                x: -194, // -500 + 300 + 6
                y: 398,  // 400 + (40 - 44) / 2
                app_name: "Chrome.exe".to_string(),
            }
        );
    }

    #[test]
    fn computes_physical_badge_placement_on_mixed_dpi_secondary_monitor() {
        let mut ctrl = InputTriggerController::new(1000);
        // Вторичный 4K-монитор справа от 1080p-монитора с масштабом 150% в физических координатах.
        let hidpi_mon = MonitorBounds {
            x: 1920,
            y: 0,
            width: 3840,
            height: 2100,
        };
        let mut input = sample_input();
        input.rect = ScreenRect {
            x: 2100,
            y: 300,
            width: 600,
            height: 54,
        };

        // scale = 1.5 -> badge_size = 66, gap = 9, margin = 12.
        let decision = ctrl.evaluate_with_scale(Some(&input), Some(hidpi_mon), false, 1.5);
        assert_eq!(
            decision,
            TriggerDecision::Show {
                x: 2709, // 2100 + 600 + 9
                y: 294,  // 300 + (54 - 66) / 2
                app_name: "Chrome.exe".to_string(),
            }
        );

        // Поле у правого края 150%-монитора переворачивает бейдж влево и зажимает по масштабированному отступу.
        let mut near_right = sample_input();
        near_right.rect = ScreenRect {
            x: 5200,
            y: 6,
            width: 540,
            height: 45,
        };
        let decision = ctrl.evaluate_with_scale(Some(&near_right), Some(hidpi_mon), false, 1.5);
        assert_eq!(
            decision,
            TriggerDecision::Show {
                x: 5125, // 5200 - 66 - 9
                y: 12,   // clamped to 0 + 12
                app_name: "Chrome.exe".to_string(),
            }
        );
    }

    #[test]
    fn anchors_badge_beside_caret_inside_large_editor_and_keeps_dismiss_while_typing() {
        let mut ctrl = InputTriggerController::new(1000);
        let mon = Some(hd_monitor());
        let mut editor = sample_input();
        editor.rect = ScreenRect {
            x: 100,
            y: 100,
            width: 1400,
            height: 600,
        };
        editor.caret = Some(ScreenRect {
            x: 260,
            y: 220,
            width: 2,
            height: 20,
        });

        // Бейдж ставится прямо рядом с кареткой (260 + 2 + 8 = 270), а не у правого края 1400px-редактора.
        assert_eq!(
            ctrl.evaluate(Some(&editor), mon, false),
            TriggerDecision::Show {
                x: 270,
                y: 208, // 220 + (20 - 44) / 2
                app_name: "Chrome.exe".to_string(),
            }
        );

        // При правом клике dismiss сохраняется даже когда каретка двигается дальше по строке.
        ctrl.dismiss_current();
        editor.caret = Some(ScreenRect {
            x: 340,
            y: 220,
            width: 2,
            height: 20,
        });
        assert_eq!(ctrl.evaluate(Some(&editor), mon, false), TriggerDecision::Hide);
    }

    #[test]
    fn flips_caret_badge_to_left_near_right_edge() {
        let mut ctrl = InputTriggerController::new(1000);
        let mon = Some(hd_monitor());
        let mut input = sample_input();
        input.rect = ScreenRect {
            x: 1200,
            y: 200,
            width: 710,
            height: 40,
        };
        input.caret = Some(ScreenRect {
            x: 1890,
            y: 210,
            width: 2,
            height: 20,
        });

        // Справа от каретки места нет -> бейдж уходит слева от каретки (1890 - 44 - 8 = 1838).
        assert_eq!(
            ctrl.evaluate(Some(&input), mon, false),
            TriggerDecision::Show {
                x: 1838,
                y: 198,
                app_name: "Chrome.exe".to_string(),
            }
        );
    }
}
