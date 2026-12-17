use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::adb_local;
use crate::coder_cli;

/// Short budget for the adb environment probe.
const ADB_ENV_TIMEOUT: Duration = Duration::from_secs(4);

/// Snapshot of the local tooling shown in the UI "Environnement" panel.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentInfo {
    pub adb_version: Option<String>,
    pub adb_error: Option<String>,
    pub coder_version: Option<String>,
    pub coder_error: Option<String>,
    pub coder_logged_in: Option<bool>,
}

async fn probe_adb() -> (Option<String>, Option<String>) {
    match tokio::time::timeout(ADB_ENV_TIMEOUT, adb_local::protocol_version()).await {
        Ok(Ok(version)) => (Some(version), None),
        Ok(Err(err)) => (None, Some(err.to_string())),
        Err(_) => (
            None,
            Some(format!("délai dépassé ({}s)", ADB_ENV_TIMEOUT.as_secs())),
        ),
    }
}

async fn probe_coder() -> (Option<String>, Option<String>, Option<bool>) {
    match coder_cli::version().await {
        Ok(version) => match coder_cli::whoami_logged_in().await {
            Ok(logged_in) => (Some(version), None, Some(logged_in)),
            Err(err) => (Some(version), Some(err.to_string()), None),
        },
        Err(err) => (None, Some(err.to_string()), None),
    }
}

/// Runs the adb and coder probes concurrently so the UI is never blocked.
pub async fn collect_environment() -> EnvironmentInfo {
    let ((adb_version, adb_error), (coder_version, coder_error, coder_logged_in)) =
        tokio::join!(probe_adb(), probe_coder());

    EnvironmentInfo {
        adb_version,
        adb_error,
        coder_version,
        coder_error,
        coder_logged_in,
    }
}

#[cfg(test)]
mod tests {
    use super::EnvironmentInfo;

    #[test]
    fn serializes_with_camel_case_keys() {
        let info = EnvironmentInfo {
            adb_version: Some("1.0.41".to_string()),
            adb_error: None,
            coder_version: Some("v2.20.1".to_string()),
            coder_error: None,
            coder_logged_in: Some(true),
        };
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json["adbVersion"], "1.0.41");
        assert_eq!(json["coderVersion"], "v2.20.1");
        assert_eq!(json["coderLoggedIn"], true);
        assert!(json["adbError"].is_null());
    }
}
