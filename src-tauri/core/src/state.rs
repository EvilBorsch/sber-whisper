use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationPhase {
    Idle,
    Starting,
    Recording,
    Transcribing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MachineEffect {
    ShowPopup,
    HideTrigger,
    SendStartRecording { session_id: u64 },
    SendStopAndTranscribe { session_id: u64 },
    SendCancel { session_id: u64 },
    EmitAsrEvent(Value),
    InsertTranscript { session_id: u64, text: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeStatus {
    pub phase: DictationPhase,
    pub model_ready: bool,
    pub model_loading: bool,
    pub model: Option<String>,
    pub device: Option<String>,
    pub last_latency_ms: Option<u64>,
    pub sidecar_running: bool,
}

#[derive(Debug, Clone)]
pub struct DictationMachine {
    pub phase: DictationPhase,
    pub session_id: u64,
    pub model_ready: bool,
    pub model_loading: bool,
    pub last_error: Option<String>,
    pub last_latency_ms: Option<u64>,
    pub last_device: Option<String>,
    pub last_model: Option<String>,
}

impl Default for DictationMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl DictationMachine {
    pub fn new() -> Self {
        Self {
            phase: DictationPhase::Idle,
            session_id: 0,
            model_ready: false,
            model_loading: false,
            last_error: None,
            last_latency_ms: None,
            last_device: None,
            last_model: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.phase != DictationPhase::Idle
    }

    pub fn runtime_status(&self, sidecar_running: bool) -> RuntimeStatus {
        RuntimeStatus {
            phase: self.phase,
            model_ready: self.model_ready,
            model_loading: self.model_loading,
            model: self.last_model.clone(),
            device: self.last_device.clone(),
            last_latency_ms: self.last_latency_ms,
            sidecar_running,
        }
    }

    fn start_fresh_session(&mut self) -> Vec<MachineEffect> {
        self.session_id += 1;
        let session_id = self.session_id;
        self.phase = DictationPhase::Starting;
        self.last_error = None;

        vec![
            MachineEffect::HideTrigger,
            MachineEffect::ShowPopup,
            MachineEffect::EmitAsrEvent(json!({
                "event": "dictation_starting",
                "session_id": session_id,
            })),
            MachineEffect::SendStartRecording { session_id },
        ]
    }

    pub fn on_toggle(&mut self) -> Vec<MachineEffect> {
        match self.phase {
            DictationPhase::Idle => self.start_fresh_session(),
            DictationPhase::Starting | DictationPhase::Recording => {
                self.phase = DictationPhase::Transcribing;
                vec![MachineEffect::SendStopAndTranscribe {
                    session_id: self.session_id,
                }]
            }
            DictationPhase::Transcribing => {
                // Отменяем зависшее/старое распознавание и сразу стартуем новую сессию.
                let old_session = self.session_id;
                let mut effects = vec![MachineEffect::SendCancel {
                    session_id: old_session,
                }];
                effects.extend(self.start_fresh_session());
                effects
            }
        }
    }

    pub fn on_start_from_trigger(&mut self) -> Vec<MachineEffect> {
        match self.phase {
            DictationPhase::Idle => self.start_fresh_session(),
            DictationPhase::Transcribing => {
                let old_session = self.session_id;
                let mut effects = vec![MachineEffect::SendCancel {
                    session_id: old_session,
                }];
                effects.extend(self.start_fresh_session());
                effects
            }
            DictationPhase::Starting | DictationPhase::Recording => Vec::new(),
        }
    }

    pub fn on_cancel(&mut self) -> Vec<MachineEffect> {
        let was_active = self.phase != DictationPhase::Idle;
        let cancelled_session = self.session_id;
        self.session_id += 1;
        self.phase = DictationPhase::Idle;
        if was_active {
            vec![MachineEffect::SendCancel {
                session_id: cancelled_session,
            }]
        } else {
            Vec::new()
        }
    }

    pub fn on_command_failed(
        &mut self,
        session_id: Option<u64>,
        message: String,
    ) -> Vec<MachineEffect> {
        if let Some(sid) = session_id {
            if sid != self.session_id {
                return Vec::new();
            }
        }

        self.phase = DictationPhase::Idle;
        self.model_loading = false;
        self.last_error = Some(message.clone());

        let payload = match session_id {
            Some(sid) => json!({ "event": "error", "session_id": sid, "message": message }),
            None => json!({ "event": "error", "message": message }),
        };

        vec![
            MachineEffect::ShowPopup,
            MachineEffect::EmitAsrEvent(payload),
        ]
    }

    pub fn on_sidecar_event(&mut self, event: &Value) -> Vec<MachineEffect> {
        // Отбрасываем запоздавшие события от прошлых сессий, чтобы старый текст не вставился.
        if let Some(ev_session) = event.get("session_id").and_then(Value::as_u64) {
            if ev_session != self.session_id {
                return Vec::new();
            }
        }

        let event_name = event.get("event").and_then(Value::as_str).unwrap_or("");
        match event_name {
            "ready" => {
                if let Some(device) = event.get("device").and_then(Value::as_str) {
                    self.last_device = Some(device.to_string());
                }
                if let Some(model) = event.get("model").and_then(Value::as_str) {
                    self.last_model = Some(model.to_string());
                }
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "model_loading" => {
                self.model_loading = true;
                if let Some(model) = event.get("model").and_then(Value::as_str) {
                    self.last_model = Some(model.to_string());
                }
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "model_loaded" => {
                self.model_loading = false;
                self.model_ready = true;
                if let Some(device) = event.get("device").and_then(Value::as_str) {
                    self.last_device = Some(device.to_string());
                }
                if let Some(model) = event.get("model").and_then(Value::as_str) {
                    self.last_model = Some(model.to_string());
                }
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "model_unloaded" => {
                self.model_ready = false;
                self.model_loading = false;
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "model_load_failed" => {
                self.model_ready = false;
                self.model_loading = false;
                self.last_error = event
                    .get("message")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "recording_started" => {
                if self.phase == DictationPhase::Idle {
                    return Vec::new();
                }
                self.phase = DictationPhase::Recording;
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "recording_stopped" => {
                if self.phase == DictationPhase::Idle {
                    return Vec::new();
                }
                self.phase = DictationPhase::Transcribing;
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "metrics" => {
                if let Some(ms) = event
                    .get("latency_ms")
                    .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.round() as u64)))
                {
                    self.last_latency_ms = Some(ms);
                }
                if let Some(device) = event.get("device").and_then(Value::as_str) {
                    self.last_device = Some(device.to_string());
                }
                if let Some(model) = event.get("model").and_then(Value::as_str) {
                    self.last_model = Some(model.to_string());
                }
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "final_transcript" => {
                if self.phase == DictationPhase::Idle {
                    return Vec::new();
                }
                self.phase = DictationPhase::Idle;
                let mut effects = vec![MachineEffect::EmitAsrEvent(event.clone())];
                if let Some(text) = event.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        effects.push(MachineEffect::InsertTranscript {
                            session_id: self.session_id,
                            text: text.to_string(),
                        });
                    }
                }
                effects
            }
            "job_cancelled" => {
                self.phase = DictationPhase::Idle;
                vec![MachineEffect::EmitAsrEvent(event.clone())]
            }
            "error" => {
                // Сброс в Idle гарантирует, что хоткей никогда не застрянет в активном состоянии.
                self.phase = DictationPhase::Idle;
                self.model_loading = false;
                self.last_error = event
                    .get("message")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                vec![
                    MachineEffect::ShowPopup,
                    MachineEffect::EmitAsrEvent(event.clone()),
                ]
            }
            _ => vec![MachineEffect::EmitAsrEvent(event.clone())],
        }
    }

    pub fn on_sidecar_disconnected(&mut self) -> Vec<MachineEffect> {
        let was_active = self.phase != DictationPhase::Idle;
        self.phase = DictationPhase::Idle;
        self.model_ready = false;
        self.model_loading = false;

        if !was_active {
            return Vec::new();
        }

        let message = "ASR sidecar disconnected. It will restart on next action.".to_string();
        self.last_error = Some(message.clone());
        vec![
            MachineEffect::ShowPopup,
            MachineEffect::EmitAsrEvent(json!({
                "event": "error",
                "session_id": self.session_id,
                "message": message,
            })),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_dictation_lifecycle_tracks_session_id_and_inserts_transcript() {
        let mut machine = DictationMachine::new();
        assert_eq!(machine.phase, DictationPhase::Idle);

        let effects = machine.on_toggle();
        assert_eq!(machine.phase, DictationPhase::Starting);
        assert_eq!(machine.session_id, 1);
        assert_eq!(
            effects,
            vec![
                MachineEffect::HideTrigger,
                MachineEffect::ShowPopup,
                MachineEffect::EmitAsrEvent(json!({
                    "event": "dictation_starting",
                    "session_id": 1,
                })),
                MachineEffect::SendStartRecording { session_id: 1 },
            ]
        );

        let _ = machine.on_sidecar_event(&json!({
            "event": "recording_started",
            "session_id": 1,
        }));
        assert_eq!(machine.phase, DictationPhase::Recording);

        let stop_effects = machine.on_toggle();
        assert_eq!(machine.phase, DictationPhase::Transcribing);
        assert_eq!(
            stop_effects,
            vec![MachineEffect::SendStopAndTranscribe { session_id: 1 }]
        );

        let transcript_ev = json!({
            "event": "final_transcript",
            "session_id": 1,
            "text": "Привет мир",
        });
        let done_effects = machine.on_sidecar_event(&transcript_ev);
        assert_eq!(machine.phase, DictationPhase::Idle);
        assert_eq!(
            done_effects,
            vec![
                MachineEffect::EmitAsrEvent(transcript_ev),
                MachineEffect::InsertTranscript {
                    session_id: 1,
                    text: "Привет мир".to_string(),
                },
            ]
        );
    }

    #[test]
    fn toggle_during_transcribing_cancels_old_session_and_drops_stale_transcript() {
        let mut machine = DictationMachine::new();
        let _ = machine.on_toggle(); // session 1 -> Starting
        let _ = machine.on_toggle(); // session 1 -> Transcribing
        assert_eq!(machine.phase, DictationPhase::Transcribing);

        let effects = machine.on_toggle();
        assert_eq!(machine.session_id, 2);
        assert_eq!(machine.phase, DictationPhase::Starting);
        assert_eq!(effects[0], MachineEffect::SendCancel { session_id: 1 });
        assert!(effects.contains(&MachineEffect::SendStartRecording { session_id: 2 }));

        // Запоздавший результат от сессии 1 должен быть полностью проигнорирован.
        let stale = machine.on_sidecar_event(&json!({
            "event": "final_transcript",
            "session_id": 1,
            "text": "старый текст",
        }));
        assert!(stale.is_empty());
        assert_eq!(machine.phase, DictationPhase::Starting);
        assert_eq!(machine.session_id, 2);
    }

    #[test]
    fn error_event_resets_phase_to_idle_so_hotkey_never_sticks() {
        let mut machine = DictationMachine::new();
        let _ = machine.on_toggle();
        let _ = machine.on_sidecar_event(&json!({
            "event": "recording_started",
            "session_id": 1,
        }));

        let err_ev = json!({
            "event": "error",
            "session_id": 1,
            "message": "Microphone unavailable",
        });
        let effects = machine.on_sidecar_event(&err_ev);
        assert_eq!(machine.phase, DictationPhase::Idle);
        assert_eq!(
            machine.last_error.as_deref(),
            Some("Microphone unavailable")
        );
        assert_eq!(
            effects,
            vec![
                MachineEffect::ShowPopup,
                MachineEffect::EmitAsrEvent(err_ev),
            ]
        );

        // Следующее нажатие хоткея снова запускает новую сессию 2.
        let restart = machine.on_toggle();
        assert_eq!(machine.session_id, 2);
        assert_eq!(machine.phase, DictationPhase::Starting);
        assert!(restart.contains(&MachineEffect::SendStartRecording { session_id: 2 }));
    }

    #[test]
    fn sidecar_disconnect_emits_recovery_only_when_active() {
        let mut machine = DictationMachine::new();
        machine.model_ready = true;

        let idle_effects = machine.on_sidecar_disconnected();
        assert!(idle_effects.is_empty());
        assert!(!machine.model_ready);
        assert_eq!(machine.phase, DictationPhase::Idle);

        let _ = machine.on_toggle();
        let active_effects = machine.on_sidecar_disconnected();
        assert_eq!(machine.phase, DictationPhase::Idle);
        assert_eq!(active_effects.len(), 2);
        assert_eq!(active_effects[0], MachineEffect::ShowPopup);
    }

    #[test]
    fn start_from_trigger_ignores_when_already_recording() {
        let mut machine = DictationMachine::new();
        let _ = machine.on_start_from_trigger();
        assert_eq!(machine.phase, DictationPhase::Starting);
        assert_eq!(machine.session_id, 1);

        let ignored = machine.on_start_from_trigger();
        assert!(ignored.is_empty());
        assert_eq!(machine.session_id, 1);
    }

    #[test]
    fn tracks_model_and_metrics_in_runtime_status() {
        let mut machine = DictationMachine::new();
        let _ = machine.on_sidecar_event(&json!({
            "event": "model_loading",
            "model": "gigaam-v4-e2e-rnnt",
        }));
        assert!(machine.model_loading);
        assert!(!machine.model_ready);

        let _ = machine.on_sidecar_event(&json!({
            "event": "model_loaded",
            "model": "gigaam-v4-e2e-rnnt",
            "device": "cpu",
        }));
        let _ = machine.on_sidecar_event(&json!({
            "event": "metrics",
            "latency_ms": 240,
        }));

        let status = machine.runtime_status(true);
        assert!(status.model_ready);
        assert!(!status.model_loading);
        assert_eq!(status.model.as_deref(), Some("gigaam-v4-e2e-rnnt"));
        assert_eq!(status.device.as_deref(), Some("cpu"));
        assert_eq!(status.last_latency_ms, Some(240));
        assert!(status.sidecar_running);
    }

    #[test]
    fn empty_final_transcript_does_not_trigger_insert() {
        let mut machine = DictationMachine::new();
        let _ = machine.on_toggle();
        let effects = machine.on_sidecar_event(&json!({
            "event": "final_transcript",
            "session_id": 1,
            "text": "",
        }));
        assert_eq!(machine.phase, DictationPhase::Idle);
        assert_eq!(effects.len(), 1);
    }

    #[test]
    fn late_final_transcript_after_cancel_is_dropped_and_never_inserts() {
        let mut machine = DictationMachine::new();
        let _ = machine.on_toggle(); // session 1 -> Starting
        let _ = machine.on_toggle(); // session 1 -> Transcribing
        assert_eq!(machine.session_id, 1);

        let cancel_effects = machine.on_cancel();
        assert_eq!(machine.phase, DictationPhase::Idle);
        assert_eq!(machine.session_id, 2);
        assert_eq!(
            cancel_effects,
            vec![MachineEffect::SendCancel { session_id: 1 }]
        );

        // Повторная отмена в Idle не шлёт лишний cancel_current.
        let idle_cancel = machine.on_cancel();
        assert!(idle_cancel.is_empty());

        // Запоздавший transcript с прежним session_id отбрасывается.
        let stale_with_id = machine.on_sidecar_event(&json!({
            "event": "final_transcript",
            "session_id": 1,
            "text": "не должен вставиться",
        }));
        assert!(stale_with_id.is_empty());

        // Даже без session_id в Idle ни transcript, ни recording_* не проходят.
        let stale_without_id = machine.on_sidecar_event(&json!({
            "event": "final_transcript",
            "text": "не должен вставиться",
        }));
        assert!(stale_without_id.is_empty());
        assert!(machine
            .on_sidecar_event(&json!({ "event": "recording_started" }))
            .is_empty());
        assert!(machine
            .on_sidecar_event(&json!({ "event": "recording_stopped" }))
            .is_empty());
        assert_eq!(machine.phase, DictationPhase::Idle);
    }

    #[test]
    fn model_unloaded_and_load_failed_clear_model_flags() {
        let mut machine = DictationMachine::new();
        let _ = machine.on_sidecar_event(&json!({
            "event": "model_loading",
            "model": "gigaam-v4-e2e-rnnt",
        }));
        let _ = machine.on_sidecar_event(&json!({
            "event": "model_loaded",
            "model": "gigaam-v4-e2e-rnnt",
            "device": "cpu",
        }));
        assert!(machine.model_ready);
        assert!(!machine.model_loading);

        let unloaded_ev = json!({ "event": "model_unloaded" });
        let effects = machine.on_sidecar_event(&unloaded_ev);
        assert!(!machine.model_ready);
        assert!(!machine.model_loading);
        assert_eq!(effects, vec![MachineEffect::EmitAsrEvent(unloaded_ev)]);

        let _ = machine.on_sidecar_event(&json!({
            "event": "model_loading",
            "model": "gigaam-v4-e2e-rnnt",
        }));
        assert!(machine.model_loading);

        let failed_ev = json!({
            "event": "model_load_failed",
            "message": "checksum mismatch",
        });
        let effects = machine.on_sidecar_event(&failed_ev);
        assert!(!machine.model_ready);
        assert!(!machine.model_loading);
        assert_eq!(machine.last_error.as_deref(), Some("checksum mismatch"));
        assert_eq!(effects, vec![MachineEffect::EmitAsrEvent(failed_ev)]);
    }
}
