//! Which requests may take longer than the rest, for floord and the gateway in front of it: one
//! that gave up first would leave the other working for nobody.

use std::time::Duration;

/// How long a request may take that waits for a device to run something: the longest command
/// (five minutes), and the device's time to answer and to stop it.
pub const DEVICE_TIMEOUT: Duration = Duration::from_secs(360);

/// Whether a request may wait for a device: Floor Connect's, and an AI tool's, which can ask for
/// any of those.
pub fn waits_for_a_device(path: &str) -> bool {
    path.trim_end_matches('/') == "/mcp"
        || (path.starts_with("/v1/projects/") && path.contains("/connect/"))
}

#[cfg(test)]
mod tests {
    use super::waits_for_a_device;

    #[test]
    fn connect_and_ai_tools_wait() {
        for path in [
            "/mcp",
            "/v1/projects/sl/devices/GW-1/connect/run",
            "/v1/projects/sl/connect/shells/01a2",
        ] {
            assert!(waits_for_a_device(path), "{path}");
        }
        for path in ["/v1/projects/sl/devices", "/connect/run", "/mcp/x", "/"] {
            assert!(!waits_for_a_device(path), "{path}");
        }
    }
}
