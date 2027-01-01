//! System notifications for the transitions that matter:
//! - `Ready` → `Error`: the bridge was lost (device unplugged, SSH tunnel
//!   dropped, device gone from the workspace);
//! - `Error`/`Idle` → `Ready`: the bridge is back.
//!
//! The transition logic lives in pure functions so it is unit-testable without
//! a notification daemon or a Tauri app handle.

use tauri::AppHandle;
use tauri_plugin_notification::{NotificationExt, PermissionState};

use crate::manager::Phase;
use crate::tray;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationEvent {
    pub title: String,
    pub body: String,
}

/// Relay the phase change to the user and return the notification to show,
/// if any. At most one notification per transition; repeated states (2 s monitor
/// ticks, repeated `Ready`) return `None`.
pub fn transition_notification(
    previous: Phase,
    next: Phase,
    workspace: Option<&str>,
    message: &str,
) -> Option<NotificationEvent> {
    let workspace = workspace.map(str::trim).filter(|value| !value.is_empty());
    let detail = message.trim();

    match (previous, next) {
        (Phase::Ready, Phase::Error) => {
            let body = match (workspace, detail.is_empty()) {
                (Some(ws), false) => format!("{ws} — {detail}"),
                (Some(ws), true) => format!("{ws} — le pont a été interrompu"),
                (None, false) => detail.to_string(),
                (None, true) => "le pont a été interrompu".to_string(),
            };
            Some(NotificationEvent {
                title: "Coder Bridge — pont perdu".to_string(),
                body,
            })
        }
        (Phase::Error | Phase::Idle, Phase::Ready) => {
            let body = match workspace {
                Some(ws) => format!("{ws} — appareil visible dans le workspace"),
                None => "appareil visible dans le workspace".to_string(),
            };
            Some(NotificationEvent {
                title: "Coder Bridge — pont rétabli".to_string(),
                body,
            })
        }
        _ => None,
    }
}

/// Remember the last notified phase so each transition notifies exactly once,
/// regardless of how many times a state is re-emitted.
#[derive(Debug)]
pub struct Notifier {
    last_notified: Option<Phase>,
}

impl Notifier {
    pub fn new() -> Self {
        Self {
            last_notified: None,
        }
    }

    /// Decide whether a notification should be sent for this phase change and
    /// update the anti-spam state. Returns `None` when nothing should fire.
    ///
    /// `last_notified` only tracks the last phase that actually produced a
    /// notification: intermediate phases (`Detecting`, `Preparing`, `Tunneling`,
    /// `Disconnecting`) don't consume the slot, and repeated emissions of the
    /// same phase never notify twice.
    pub fn on_transition(
        &mut self,
        previous: Phase,
        next: Phase,
        workspace: Option<&str>,
        message: &str,
    ) -> Option<NotificationEvent> {
        let event = transition_notification(previous, next, workspace, message)?;
        if self.last_notified == Some(next) {
            return None;
        }
        self.last_notified = Some(next);
        Some(event)
    }

    /// Reset the anti-spam state (called when notifications are disabled or the
    /// bridge is torn down so a later incident can notify again).
    pub fn reset(&mut self) {
        self.last_notified = None;
    }
}

impl Default for Notifier {
    fn default() -> Self {
        Self::new()
    }
}

/// Show a native notification. Must never break the bridge: every failure
/// (missing notification daemon, denied permission, plugin error) is ignored.
pub fn show(app: &AppHandle, event: NotificationEvent) {
    let notification = app.notification();
    match notification.permission_state() {
        Ok(PermissionState::Granted) => {}
        _ => {
            // Ask once; on desktop this resolves to Granted without prompting.
            if !matches!(
                notification.request_permission(),
                Ok(PermissionState::Granted)
            ) {
                return;
            }
        }
    }

    let _ = notification
        .builder()
        .title(event.title)
        .body(event.body)
        .show();
}

/// Route a click on any notification back to the main window.
pub fn register_click_handler(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |action| {
        if action.action_id() == "tap" {
            tray::show_main(&handle);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifies_when_the_bridge_is_lost_with_workspace_and_error() {
        let event = transition_notification(
            Phase::Ready,
            Phase::Error,
            Some("alice/api"),
            "coder ssh s'est arrêté (code 255)",
        )
        .expect("notification");
        assert!(event.title.contains("perdu"));
        assert!(event.body.contains("alice/api"));
        assert!(event.body.contains("code 255"));
    }

    #[test]
    fn notifies_when_the_bridge_recovers_from_error_or_idle() {
        let from_error = transition_notification(
            Phase::Error,
            Phase::Ready,
            Some("alice/api"),
            "Appareil visible dans le workspace",
        )
        .expect("notification");
        assert!(from_error.title.contains("rétabli"));
        assert!(from_error.body.contains("alice/api"));

        let from_idle = transition_notification(
            Phase::Idle,
            Phase::Ready,
            Some("bob/web"),
            "Appareil visible dans le workspace",
        )
        .expect("notification");
        assert!(from_idle.title.contains("rétabli"));
    }

    #[test]
    fn ignores_transitions_that_do_not_matter() {
        assert!(transition_notification(Phase::Idle, Phase::Idle, None, "Prêt").is_none());
        assert!(transition_notification(
            Phase::Ready,
            Phase::Ready,
            Some("alice/api"),
            "Appareil visible dans le workspace"
        )
        .is_none());
        assert!(transition_notification(
            Phase::Detecting,
            Phase::Preparing,
            Some("alice/api"),
            "Vérification du workspace…"
        )
        .is_none());
        assert!(
            transition_notification(Phase::Error, Phase::Error, Some("alice/api"), "erreur")
                .is_none()
        );
        assert!(transition_notification(
            Phase::Ready,
            Phase::Idle,
            Some("alice/api"),
            "Déconnecté"
        )
        .is_none());
    }

    #[test]
    fn notifier_fires_once_per_transition_and_not_on_repeated_ticks() {
        let mut notifier = Notifier::new();

        // First Ready from Idle notifies (recovery/initial connection).
        assert!(notifier
            .on_transition(
                Phase::Idle,
                Phase::Ready,
                Some("alice/api"),
                "Appareil visible dans le workspace"
            )
            .is_some());
        // A repeated Ready must not notify again.
        assert!(notifier
            .on_transition(
                Phase::Ready,
                Phase::Ready,
                Some("alice/api"),
                "Appareil visible dans le workspace"
            )
            .is_none());
        // Transition to Error notifies once.
        let lost = notifier
            .on_transition(
                Phase::Ready,
                Phase::Error,
                Some("alice/api"),
                "tunnel perdu",
            )
            .expect("lost notification");
        assert!(lost.title.contains("perdu"));
        // Repeated Error emissions (e.g. fail then fail_message) are suppressed.
        assert!(notifier
            .on_transition(
                Phase::Error,
                Phase::Error,
                Some("alice/api"),
                "tunnel perdu"
            )
            .is_none());
        // Recovery notifies again.
        let back = notifier
            .on_transition(
                Phase::Error,
                Phase::Ready,
                Some("alice/api"),
                "Appareil visible dans le workspace",
            )
            .expect("recovery notification");
        assert!(back.title.contains("rétabli"));

        // A second ready cycle after an intermediate phase still notifies.
        assert!(notifier
            .on_transition(
                Phase::Ready,
                Phase::Error,
                Some("alice/api"),
                "tunnel perdu"
            )
            .is_some());
        assert!(notifier
            .on_transition(
                Phase::Error,
                Phase::Ready,
                Some("alice/api"),
                "Appareil visible dans le workspace"
            )
            .is_some());
    }

    #[test]
    fn notifier_reset_allows_a_new_incident_to_notify() {
        let mut notifier = Notifier::new();
        assert!(notifier
            .on_transition(Phase::Ready, Phase::Error, Some("alice/api"), "perdu")
            .is_some());
        notifier.reset();
        assert!(notifier
            .on_transition(Phase::Ready, Phase::Error, Some("alice/api"), "perdu")
            .is_some());
    }
}
