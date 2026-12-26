pub mod history;
pub mod settings;
pub mod state;
pub mod trigger;
pub mod updates;

pub use history::RecentTranscripts;
pub use settings::{parse_settings_json, validate_settings, AppSettings};
pub use state::{DictationMachine, DictationPhase, MachineEffect, RuntimeStatus};
pub use trigger::{
    ButtonAnchor, Caret, FocusedInput, InputTriggerController, MonitorBounds, ScreenRect, TriggerDecision,
    BUTTON_SIZE,
};
pub use updates::{is_check_due, InstallMoment};
