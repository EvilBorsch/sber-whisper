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
const CARET_GAP: i32 = 2;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caret {
    At(ScreenRect),
    // VS Code сообщает только строку: прямоугольник стоит там, где начинается её текст.
    Line(ScreenRect),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusedInput {
    pub rect: ScreenRect,
    pub caret: Option<Caret>,
    // Общее число нажатий клавиш. None, если система его не считает: тогда о наборе говорит сдвиг курсора.
    pub key_presses: Option<u32>,
    pub app_name: String,
    pub pid: u32,
    pub is_editable: bool,
    pub is_password: bool,
}

// Место кнопки в покое и границы, в которых она растёт во время записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonAnchor {
    left: i32,
    center_y: i32,
    min_left: i32,
    max_right: i32,
}

impl ButtonAnchor {
    pub fn frame(self, width: i32, height: i32) -> ScreenRect {
        ScreenRect {
            x: self.left.min(self.max_right - width).max(self.min_left),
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
    caret: Option<Caret>,
    key_presses: Option<u32>,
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
                            anchor: place_button(input, monitor, scale),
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
                let caret_moved = field.caret != input.caret;
                let typing = match input.key_presses {
                    Some(_) => field.key_presses != input.key_presses,
                    None => caret_moved,
                };
                if typing {
                    field.visible_from = now + TYPING_PAUSE;
                } else if caret_moved || field.rect != input.rect {
                    field.visible_from = field.visible_from.max(now + APPEAR_DELAY);
                }
                field.rect = input.rect;
                field.caret = input.caret;
                field.key_presses = input.key_presses;
            }
            None => {
                self.field = Some(TrackedField {
                    pid: input.pid,
                    rect: input.rect,
                    caret: input.caret,
                    key_presses: input.key_presses,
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

fn place_button(input: &FocusedInput, monitor: Option<MonitorBounds>, scale: f64) -> ButtonAnchor {
    let size = scaled(BUTTON_SIZE, scale);
    let margin = scaled(MONITOR_MARGIN, scale);
    let (screen_left, screen_top, screen_right, screen_bottom) =
        monitor.map_or((i32::MIN, i32::MIN, i32::MAX, i32::MAX), |mon| {
            (
                mon.x + margin,
                mon.y + margin,
                mon.x + mon.width - margin,
                mon.y + mon.height - margin,
            )
        });
    let field = input.rect;
    let field_right = field.x + field.width;

    let (left, center_y, max_right) = match input.caret {
        Some(Caret::At(caret)) => {
            let after_caret = caret.x + caret.width + scaled(CARET_GAP, scale);
            let line_bottom = caret.y + caret.height;
            if after_caret + size <= field_right.min(screen_right) {
                (after_caret, caret.y + caret.height / 2, screen_right)
            } else if line_bottom + size <= screen_bottom {
                (caret.x - size / 2, line_bottom + size / 2, screen_right)
            } else {
                (caret.x - size / 2, caret.y - size / 2, screen_right)
            }
        }
        Some(Caret::Line(line)) => {
            let left = (line.x - size).max(field.x);
            (left, line.y + line.height / 2, left + size)
        }
        None => {
            let middle = field.y + field.height / 2;
            let (right, center_y) = if field.width < scaled(MIN_WIDTH_FOR_INNER_BUTTON, scale) {
                // В узком поле кнопка закрыла бы текст, поэтому ставим её снаружи.
                (field_right + scaled(OUTER_GAP, scale) + size, middle)
            } else if field.height <= scaled(SINGLE_LINE_MAX_HEIGHT, scale) {
                (field_right - scaled(SINGLE_LINE_INSET, scale), middle)
            } else {
                let inset = scaled(MULTI_LINE_INSET, scale);
                (
                    field_right - inset,
                    field.y + field.height - inset - size / 2,
                )
            };
            (right - size, center_y, right)
        }
    };

    ButtonAnchor {
        left,
        center_y: center_y
            .min(screen_bottom.saturating_sub(size / 2))
            .max(screen_top.saturating_add(size / 2)),
        min_left: screen_left,
        max_right: max_right.min(screen_right),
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

        fn button_after_settling(&mut self, input: &FocusedInput) -> ScreenRect {
            let size = scaled(BUTTON_SIZE, self.scale);
            self.anchor_after_settling(input).frame(size, size)
        }
    }

    const RECORDING_WIDTH: i32 = 124;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> ScreenRect {
        ScreenRect {
            x,
            y,
            width,
            height,
        }
    }

    fn field(x: i32, y: i32, width: i32, height: i32) -> FocusedInput {
        FocusedInput {
            rect: rect(x, y, width, height),
            caret: None,
            key_presses: Some(0),
            app_name: "Google Chrome".to_string(),
            pid: 4242,
            is_editable: true,
            is_password: false,
        }
    }

    #[test]
    fn button_stands_right_after_the_caret_and_grows_away_from_the_text() {
        let mut desktop = Desktop::new();

        // Чат: курсор после набранного слова, кнопка на той же строке сразу за ним.
        let mut chat = field(200, 300, 700, 54);
        chat.caret = Some(Caret::At(rect(290, 308, 1, 18)));
        let anchor = desktop.anchor_after_settling(&chat);
        assert_eq!(
            anchor.frame(BUTTON_SIZE, BUTTON_SIZE),
            rect(293, 301, 32, 32)
        );
        // Капсула записи растёт вправо и не закрывает уже набранное.
        assert_eq!(
            anchor.frame(RECORDING_WIDTH, BUTTON_SIZE),
            rect(293, 301, 124, 32)
        );

        // Мышью переставили курсор в другое место: кнопка переезжает следом.
        chat.caret = Some(Caret::At(rect(420, 330, 1, 18)));
        assert_eq!(desktop.button_after_settling(&chat), rect(423, 323, 32, 32));
    }

    #[test]
    fn button_drops_below_the_line_when_there_is_no_room_after_the_caret() {
        let mut desktop = Desktop::new();

        // Текст дошёл до края поля поиска: правее стоит чужая кнопка, её закрывать нельзя.
        let mut search = field(200, 300, 300, 36);
        search.caret = Some(Caret::At(rect(485, 309, 1, 18)));
        assert_eq!(
            desktop.button_after_settling(&search),
            rect(469, 327, 32, 32)
        );

        // Та же ситуация в самом низу экрана: под строкой места нет, встаём над ней.
        let mut bottom = field(200, 1000, 300, 36);
        bottom.caret = Some(Caret::At(rect(485, 1009, 1, 18)));
        assert_eq!(
            desktop.button_after_settling(&bottom),
            rect(469, 977, 32, 32)
        );

        // У правого края экрана капсула записи сдвигается, но остаётся под курсором мыши.
        let mut edge = field(1500, 300, 420, 200);
        edge.caret = Some(Caret::At(rect(1860, 320, 1, 18)));
        let anchor = desktop.anchor_after_settling(&edge);
        assert_eq!(anchor.frame(BUTTON_SIZE, BUTTON_SIZE).x, 1863);
        assert_eq!(anchor.frame(RECORDING_WIDTH, BUTTON_SIZE).x, 1792);
    }

    #[test]
    fn button_stands_before_the_line_when_only_the_line_is_known() {
        let mut desktop = Desktop::new();

        // VS Code: кнопка на полосе с номерами строк и растёт влево, чтобы не закрыть код.
        let mut editor = field(317, 249, 846, 677);
        editor.caret = Some(Caret::Line(rect(383, 285, 0, 18)));
        let anchor = desktop.anchor_after_settling(&editor);
        assert_eq!(
            anchor.frame(BUTTON_SIZE, BUTTON_SIZE),
            rect(351, 278, 32, 32)
        );
        assert_eq!(anchor.frame(RECORDING_WIDTH, BUTTON_SIZE).x, 259);

        // Редактор во весь экран: слева места нет, капсула не уходит за край.
        let mut full_screen = field(0, 60, 1900, 900);
        full_screen.caret = Some(Caret::Line(rect(66, 96, 0, 18)));
        let anchor = desktop.anchor_after_settling(&full_screen);
        assert_eq!(anchor.frame(BUTTON_SIZE, BUTTON_SIZE).x, 34);
        assert_eq!(anchor.frame(RECORDING_WIDTH, BUTTON_SIZE).x, 4);
    }

    #[test]
    fn button_docks_to_the_field_edge_when_the_caret_is_unknown() {
        let mut desktop = Desktop::new();

        // Строка поиска: внутри справа по центру, при записи растёт влево.
        let search = desktop.anchor_after_settling(&field(200, 300, 400, 36));
        assert_eq!(
            search.frame(BUTTON_SIZE, BUTTON_SIZE),
            rect(564, 302, 32, 32)
        );
        assert_eq!(search.frame(RECORDING_WIDTH, BUTTON_SIZE).x, 472);

        // Письмо: правый нижний угол, левее полосы прокрутки.
        assert_eq!(
            desktop.button_after_settling(&field(200, 400, 600, 240)),
            rect(756, 596, 32, 32)
        );

        // Узкая ячейка: снаружи, чтобы не закрывать текст.
        assert_eq!(
            desktop.button_after_settling(&field(200, 700, 80, 24)),
            rect(282, 696, 32, 32)
        );
    }

    #[test]
    fn button_stays_on_screen_for_edge_fields_and_other_monitors() {
        let mut desktop = Desktop::new();
        assert_eq!(
            desktop.button_after_settling(&field(1840, 1030, 75, 24)),
            rect(1884, 1004, 32, 32)
        );

        desktop.monitor = rect(-1920, 0, 1920, 1080);
        let mut left_monitor = field(-500, 400, 300, 40);
        left_monitor.caret = Some(Caret::At(rect(-480, 411, 1, 18)));
        assert_eq!(
            desktop.button_after_settling(&left_monitor),
            rect(-477, 404, 32, 32)
        );

        // Второй монитор Windows с масштабом 150% в физических координатах.
        desktop.monitor = rect(1920, 0, 3840, 2100);
        desktop.scale = 1.5;
        let mut scaled_input = field(2100, 300, 600, 54);
        scaled_input.caret = Some(Caret::At(rect(2200, 312, 2, 30)));
        assert_eq!(
            desktop.button_after_settling(&scaled_input),
            rect(2205, 303, 48, 48)
        );
    }

    #[test]
    fn button_hides_while_typing_and_returns_to_the_caret_after_a_pause() {
        let mut desktop = Desktop::new();
        let mut message = field(300, 800, 500, 36);
        message.caret = Some(Caret::At(rect(308, 809, 1, 18)));
        assert_eq!(desktop.button_after_settling(&message).x, 311);

        for typed in 1..=20 {
            message.key_presses = Some(typed);
            message.caret = Some(Caret::At(rect(308 + typed as i32 * 8, 809, 1, 18)));
            assert_eq!(desktop.poll(Some(&message)), TriggerDecision::Hide);
        }
        assert_eq!(
            desktop.poll_for(Some(&message), 900),
            TriggerDecision::Hide,
            "short pauses between words must not flash the button"
        );
        assert_eq!(desktop.button_after_settling(&message).x, 471);

        // Поле чата выросло вверх от новой строки: это всё ещё набор, а не новое поле.
        message.rect = rect(300, 780, 500, 56);
        message.key_presses = Some(21);
        assert_eq!(desktop.poll_for(Some(&message), 900), TriggerDecision::Hide);

        // Windows и Linux не считают нажатия, там о наборе говорит сдвиг курсора.
        let mut desktop = Desktop::new();
        message.key_presses = None;
        desktop.button_after_settling(&message);
        message.caret = Some(Caret::At(rect(479, 809, 1, 18)));
        assert_eq!(desktop.poll_for(Some(&message), 900), TriggerDecision::Hide);
        desktop.button_after_settling(&message);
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
        assert_eq!(desktop.button_after_settling(&name).x, 864);

        assert_eq!(desktop.poll(None), TriggerDecision::Hide);
    }

    #[test]
    fn result_stays_visible_after_insertion_even_though_the_cursor_moved() {
        let mut desktop = Desktop::new();
        let mut message = field(300, 800, 500, 36);
        desktop.anchor_after_settling(&message);
        let shown = desktop.poll(Some(&message));

        desktop.ctrl.hold(desktop.now + Duration::from_millis(900));
        message.key_presses = Some(1);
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
        first.key_presses = Some(12);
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
