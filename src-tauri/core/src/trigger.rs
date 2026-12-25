use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

// Размер окна кнопки в покое: видимый круг 24px и поля по 4px под тень.
pub const BUTTON_SIZE: i32 = 32;
const SINGLE_LINE_MAX_HEIGHT: i32 = 60;
const SINGLE_LINE_INSET: i32 = 4;
// В многострочных полях у правого края бывает полоса прокрутки.
const MULTI_LINE_INSET: i32 = 12;
const MIN_WIDTH_FOR_INNER_BUTTON: i32 = 120;
const OUTER_GAP: i32 = 2;
const MONITOR_MARGIN: i32 = 4;
const MIN_INPUT_WIDTH: i32 = 24;
const MIN_INPUT_HEIGHT: i32 = 12;
const SAME_FIELD_TOLERANCE: i32 = 8;

const APPEAR_DELAY: Duration = Duration::from_millis(150);
const TYPING_PAUSE: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub type MonitorBounds = ScreenRect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusedInput {
    pub rect: ScreenRect,
    // Непрозрачная метка положения курсора: изменилась — значит, пользователь печатает.
    pub cursor: Option<(i64, i64)>,
    pub app_name: String,
    pub pid: u32,
    pub is_editable: bool,
    pub is_password: bool,
}

// Кнопка привязана правым краем: при записи она растёт влево и остаётся под курсором мыши.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonAnchor {
    pub right: i32,
    pub center_y: i32,
}

impl ButtonAnchor {
    pub fn frame(self, width: i32, height: i32) -> ScreenRect {
        ScreenRect {
            x: self.right - width,
            y: self.center_y - height / 2,
            width,
            height,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TriggerDecision {
    Show {
        anchor: ButtonAnchor,
        scale: f64,
        app_name: String,
    },
    Hide,
}

#[derive(Debug, Clone)]
struct TrackedField {
    pid: u32,
    rect: ScreenRect,
    cursor: Option<(i64, i64)>,
    visible_from: Instant,
    dismissed: bool,
}

impl TrackedField {
    // Поле чата растёт вверх по мере набора, поэтому смена высоты не делает его другим полем.
    fn is_same_field(&self, input: &FocusedInput) -> bool {
        let close = |a: i32, b: i32| (a - b).abs() <= SAME_FIELD_TOLERANCE;
        self.pid == input.pid
            && close(self.rect.x, input.rect.x)
            && close(self.rect.width, input.rect.width)
            && (close(self.rect.y, input.rect.y) || !close(self.rect.height, input.rect.height))
    }
}

pub struct InputTriggerController {
    self_pid: u32,
    enabled: bool,
    ignored_apps: Vec<String>,
    field: Option<TrackedField>,
    last_shown: Option<TriggerDecision>,
    hold_until: Option<Instant>,
}

impl InputTriggerController {
    pub fn new(self_pid: u32) -> Self {
        Self {
            self_pid,
            enabled: true,
            ignored_apps: Vec::new(),
            field: None,
            last_shown: None,
            hold_until: None,
        }
    }

    pub fn update_config(&mut self, enabled: bool, ignored_apps: &[String]) {
        self.enabled = enabled;
        self.ignored_apps = ignored_apps
            .iter()
            .map(|s| normalize_app_name(s))
            .filter(|s| !s.is_empty())
            .collect();
    }

    pub fn dismiss_current(&mut self) {
        if let Some(field) = self.field.as_mut() {
            field.dismissed = true;
        }
        self.last_shown = None;
        self.hold_until = None;
    }

    // Замораживает кнопку как есть: видимая успевает показать результат, скрытая не мигает во время вставки.
    pub fn hold(&mut self, until: Instant) {
        self.hold_until = Some(until);
    }

    pub fn evaluate(
        &mut self,
        input: Option<&FocusedInput>,
        monitor: Option<MonitorBounds>,
        scale: f64,
        now: Instant,
    ) -> TriggerDecision {
        if self.enabled && self.hold_until.is_some_and(|until| now < until) {
            return self.last_shown.clone().unwrap_or(TriggerDecision::Hide);
        }
        self.hold_until = None;

        let decision = match input {
            Some(input) if self.enabled && self.accepts(input, scale) => {
                self.track(input, now);
                match &self.field {
                    Some(field) if !field.dismissed && now >= field.visible_from => {
                        TriggerDecision::Show {
                            anchor: place_button(input.rect, monitor, scale),
                            scale,
                            app_name: input.app_name.clone(),
                        }
                    }
                    _ => TriggerDecision::Hide,
                }
            }
            _ => {
                self.field = None;
                TriggerDecision::Hide
            }
        };
        self.last_shown = (decision != TriggerDecision::Hide).then(|| decision.clone());
        decision
    }

    fn accepts(&self, input: &FocusedInput, scale: f64) -> bool {
        input.is_editable
            && !input.is_password
            && input.pid != self.self_pid
            && input.rect.width >= scaled(MIN_INPUT_WIDTH, scale)
            && input.rect.height >= scaled(MIN_INPUT_HEIGHT, scale)
            && !self
                .ignored_apps
                .contains(&normalize_app_name(&input.app_name))
    }

    fn track(&mut self, input: &FocusedInput, now: Instant) {
        match self
            .field
            .as_mut()
            .filter(|field| field.is_same_field(input))
        {
            Some(field) => {
                if field.cursor != input.cursor {
                    field.visible_from = now + TYPING_PAUSE;
                } else if field.rect != input.rect {
                    field.visible_from = field.visible_from.max(now + APPEAR_DELAY);
                }
                field.rect = input.rect;
                field.cursor = input.cursor;
            }
            None => {
                self.field = Some(TrackedField {
                    pid: input.pid,
                    rect: input.rect,
                    cursor: input.cursor,
                    visible_from: now + APPEAR_DELAY,
                    dismissed: false,
                });
            }
        }
    }
}

fn scaled(value: i32, scale: f64) -> i32 {
    (value as f64 * scale).round() as i32
}

fn normalize_app_name(raw: &str) -> String {
    let name = raw.trim().to_lowercase();
    name.strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".app"))
        .unwrap_or(&name)
        .to_string()
}

fn place_button(rect: ScreenRect, monitor: Option<MonitorBounds>, scale: f64) -> ButtonAnchor {
    let size = scaled(BUTTON_SIZE, scale);
    let right_edge = rect.x + rect.width;
    let is_single_line = rect.height <= scaled(SINGLE_LINE_MAX_HEIGHT, scale);

    let (right, center_y) = if rect.width < scaled(MIN_WIDTH_FOR_INNER_BUTTON, scale) {
        // В узком поле кнопка закрыла бы текст, поэтому ставим её снаружи.
        (
            right_edge + scaled(OUTER_GAP, scale) + size,
            rect.y + rect.height / 2,
        )
    } else if is_single_line {
        (
            right_edge - scaled(SINGLE_LINE_INSET, scale),
            rect.y + rect.height / 2,
        )
    } else {
        let inset = scaled(MULTI_LINE_INSET, scale);
        (right_edge - inset, rect.y + rect.height - inset - size / 2)
    };

    let Some(mon) = monitor else {
        return ButtonAnchor { right, center_y };
    };
    let margin = scaled(MONITOR_MARGIN, scale);
    let min_right = mon.x + margin + size;
    let max_right = (mon.x + mon.width - margin).max(min_right);
    let min_center = mon.y + margin + size / 2;
    let max_center = (mon.y + mon.height - margin - size / 2).max(min_center);
    ButtonAnchor {
        right: right.clamp(min_right, max_right),
        center_y: center_y.clamp(min_center, max_center),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD_MONITOR: MonitorBounds = ScreenRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };

    // Воспроизводит опрос фокуса раз в 100 мс с управляемыми часами.
    struct Desktop {
        ctrl: InputTriggerController,
        now: Instant,
        monitor: MonitorBounds,
        scale: f64,
    }

    impl Desktop {
        fn new() -> Self {
            Self {
                ctrl: InputTriggerController::new(1000),
                now: Instant::now(),
                monitor: HD_MONITOR,
                scale: 1.0,
            }
        }

        fn poll(&mut self, input: Option<&FocusedInput>) -> TriggerDecision {
            self.now += Duration::from_millis(100);
            self.ctrl
                .evaluate(input, Some(self.monitor), self.scale, self.now)
        }

        fn poll_for(&mut self, input: Option<&FocusedInput>, ms: u64) -> TriggerDecision {
            let mut last = TriggerDecision::Hide;
            for _ in 0..ms / 100 {
                last = self.poll(input);
            }
            last
        }

        fn anchor_after_settling(&mut self, input: &FocusedInput) -> ButtonAnchor {
            match self.poll_for(Some(input), 300) {
                TriggerDecision::Show { anchor, .. } => anchor,
                TriggerDecision::Hide => panic!("button is hidden for {input:?}"),
            }
        }
    }

    fn field(x: i32, y: i32, width: i32, height: i32) -> FocusedInput {
        FocusedInput {
            rect: ScreenRect {
                x,
                y,
                width,
                height,
            },
            cursor: Some((0, 0)),
            app_name: "Google Chrome".to_string(),
            pid: 4242,
            is_editable: true,
            is_password: false,
        }
    }

    #[test]
    fn button_docks_inside_the_field_and_grows_left_while_recording() {
        let mut desktop = Desktop::new();

        // Строка поиска: справа по центру.
        let search = desktop.anchor_after_settling(&field(200, 300, 400, 36));
        assert_eq!(
            search,
            ButtonAnchor {
                right: 596,
                center_y: 318
            }
        );
        // Капсула записи шире, но её правый край стоит на том же месте.
        assert_eq!(
            search.frame(BUTTON_SIZE, BUTTON_SIZE),
            ScreenRect {
                x: 564,
                y: 302,
                width: 32,
                height: 32
            }
        );
        assert_eq!(search.frame(124, BUTTON_SIZE).x, 472);

        // Письмо: правый нижний угол, левее полосы прокрутки.
        assert_eq!(
            desktop.anchor_after_settling(&field(200, 400, 600, 240)),
            ButtonAnchor {
                right: 788,
                center_y: 612
            }
        );

        // Узкая ячейка: снаружи, чтобы не закрывать текст.
        assert_eq!(
            desktop.anchor_after_settling(&field(200, 700, 80, 24)),
            ButtonAnchor {
                right: 314,
                center_y: 712
            }
        );
    }

    #[test]
    fn button_stays_on_screen_for_edge_fields_and_other_monitors() {
        let mut desktop = Desktop::new();
        assert_eq!(
            desktop.anchor_after_settling(&field(1840, 1030, 75, 24)),
            ButtonAnchor {
                right: 1916,
                center_y: 1020
            }
        );

        desktop.monitor = ScreenRect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        assert_eq!(
            desktop.anchor_after_settling(&field(-500, 400, 300, 40)),
            ButtonAnchor {
                right: -204,
                center_y: 420
            }
        );

        // Второй монитор Windows с масштабом 150% в физических координатах.
        desktop.monitor = ScreenRect {
            x: 1920,
            y: 0,
            width: 3840,
            height: 2100,
        };
        desktop.scale = 1.5;
        assert_eq!(
            desktop.anchor_after_settling(&field(2100, 300, 600, 54)),
            ButtonAnchor {
                right: 2694,
                center_y: 327
            }
        );
    }

    #[test]
    fn button_hides_while_typing_and_returns_to_the_same_place_after_a_pause() {
        let mut desktop = Desktop::new();
        let mut message = field(300, 800, 500, 36);
        let before = desktop.anchor_after_settling(&message);

        for typed in 1..=20 {
            message.cursor = Some((typed, 0));
            assert_eq!(desktop.poll(Some(&message)), TriggerDecision::Hide);
        }
        assert_eq!(
            desktop.poll_for(Some(&message), 900),
            TriggerDecision::Hide,
            "short pauses between words must not flash the button"
        );
        assert_eq!(desktop.anchor_after_settling(&message), before);

        // Поле чата выросло вверх от новой строки: это всё ещё набор, а не новое поле.
        message.rect = ScreenRect {
            x: 300,
            y: 780,
            width: 500,
            height: 56,
        };
        message.cursor = Some((21, 0));
        assert_eq!(desktop.poll_for(Some(&message), 900), TriggerDecision::Hide);
    }

    #[test]
    fn button_waits_until_focus_and_window_settle() {
        let mut desktop = Desktop::new();
        let mut name = field(200, 100, 400, 36);
        assert_eq!(desktop.poll(Some(&name)), TriggerDecision::Hide);
        desktop.anchor_after_settling(&name);

        // Окно перетаскивают: кнопка не догоняет его рывками, а появляется после остановки.
        for step in 1..=10 {
            name.rect.x = 200 + step * 30;
            assert_eq!(desktop.poll(Some(&name)), TriggerDecision::Hide);
        }
        assert_eq!(desktop.anchor_after_settling(&name).right, 896);

        assert_eq!(desktop.poll(None), TriggerDecision::Hide);
    }

    #[test]
    fn result_stays_visible_after_insertion_even_though_the_cursor_moved() {
        let mut desktop = Desktop::new();
        let mut message = field(300, 800, 500, 36);
        desktop.anchor_after_settling(&message);
        let shown = desktop.poll(Some(&message));

        desktop.ctrl.hold(desktop.now + Duration::from_millis(900));
        message.cursor = Some((48, 0));
        assert_eq!(desktop.poll_for(Some(&message), 800), shown);
        assert_eq!(desktop.poll_for(Some(&message), 200), TriggerDecision::Hide);

        // Диктовка с клавиатуры: кнопки не было, и пока вставляется текст, она не должна мигнуть.
        let mut desktop = Desktop::new();
        let message = field(300, 800, 500, 36);
        desktop.anchor_after_settling(&message);
        desktop.poll(None);
        desktop.ctrl.hold(desktop.now + Duration::from_millis(900));
        assert_eq!(desktop.poll_for(Some(&message), 800), TriggerDecision::Hide);
        desktop.anchor_after_settling(&message);
    }

    #[test]
    fn right_click_hides_the_button_until_another_field_is_focused() {
        let mut desktop = Desktop::new();
        let mut first = field(200, 300, 400, 36);
        desktop.anchor_after_settling(&first);

        desktop.ctrl.dismiss_current();
        first.cursor = Some((12, 0));
        assert_eq!(desktop.poll_for(Some(&first), 3000), TriggerDecision::Hide);

        desktop.anchor_after_settling(&field(200, 480, 400, 36));
    }

    #[test]
    fn button_never_appears_in_passwords_read_only_own_and_ignored_fields() {
        let mut desktop = Desktop::new();
        desktop
            .ctrl
            .update_config(true, &["1Password".to_string(), "Заметки".to_string()]);

        let mut password = field(200, 300, 400, 36);
        password.is_password = true;
        let mut read_only = field(200, 300, 400, 36);
        read_only.is_editable = false;
        let mut own_window = field(200, 300, 400, 36);
        own_window.pid = 1000;
        let mut ignored_exe = field(200, 300, 400, 36);
        ignored_exe.app_name = "1password.exe".to_string();
        let mut ignored_cyrillic = field(200, 300, 400, 36);
        ignored_cyrillic.app_name = "заметки".to_string();

        for input in [
            password,
            read_only,
            own_window,
            ignored_exe,
            ignored_cyrillic,
            field(200, 300, 20, 36),
            field(200, 300, 400, 10),
        ] {
            assert_eq!(
                desktop.poll_for(Some(&input), 500),
                TriggerDecision::Hide,
                "unexpected button for {input:?}"
            );
        }

        desktop.ctrl.update_config(false, &[]);
        assert_eq!(
            desktop.poll_for(Some(&field(200, 300, 400, 36)), 500),
            TriggerDecision::Hide
        );
    }
}
