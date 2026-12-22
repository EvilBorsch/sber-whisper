pub mod settings;
pub mod state;
pub mod trigger;

pub use settings::{parse_settings_json, validate_settings, AppSettings};
pub use state::{DictationMachine, DictationPhase, MachineEffect, RuntimeStatus};
pub use trigger::{
    estimate_single_line_caret_rect, FocusedInput, InputTriggerController, MonitorBounds,
    ScreenRect, TriggerDecision,
};
