use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct AdmissionConfig {
    #[serde(default = "default_interface_name")]
    pub interface_name: String,

    #[serde(default = "default_cpu_threshold")]
    pub cpu_threshold: f64,

    #[serde(default = "default_tx_dropped_threshold")]
    pub tx_dropped_threshold: u64,

    #[serde(default = "default_tx_errors_threshold")]
    pub tx_errors_threshold: u64,

    #[serde(default = "default_rx_errors_threshold")]
    pub rx_errors_threshold: u64,

    #[serde(default = "default_udp_rcvbuf_errors_threshold")]
    pub udp_rcvbuf_errors_threshold: u64,

    #[serde(default = "default_udp_sndbuf_errors_threshold")]
    pub udp_sndbuf_errors_threshold: u64,

    #[serde(default = "default_poll_interval_ms")]
    pub poll_interval_ms: u64,

    #[serde(default = "default_recovery_intervals")]
    pub recovery_intervals: u32,
}

fn default_interface_name() -> String {
    "tailscale0".to_string()
}

fn default_cpu_threshold() -> f64 {
    0.90
}

fn default_tx_dropped_threshold() -> u64 {
    1
}

fn default_tx_errors_threshold() -> u64 {
    1
}

fn default_rx_errors_threshold() -> u64 {
    1
}

fn default_udp_rcvbuf_errors_threshold() -> u64 {
    1
}

fn default_udp_sndbuf_errors_threshold() -> u64 {
    1
}

fn default_poll_interval_ms() -> u64 {
    1000
}

fn default_recovery_intervals() -> u32 {
    3
}

impl AdmissionConfig {
    pub fn from_bytes(config: &[u8]) -> Result<Self, String> {
        if config.is_empty() {
            return Ok(Self::default());
        }
        let s = std::str::from_utf8(config).map_err(|e| format!("invalid UTF-8: {e}"))?;
        serde_json::from_str(s).map_err(|e| format!("invalid JSON: {e}"))
    }
}

impl Default for AdmissionConfig {
    fn default() -> Self {
        Self {
            interface_name: default_interface_name(),
            cpu_threshold: default_cpu_threshold(),
            tx_dropped_threshold: default_tx_dropped_threshold(),
            tx_errors_threshold: default_tx_errors_threshold(),
            rx_errors_threshold: default_rx_errors_threshold(),
            udp_rcvbuf_errors_threshold: default_udp_rcvbuf_errors_threshold(),
            udp_sndbuf_errors_threshold: default_udp_sndbuf_errors_threshold(),
            poll_interval_ms: default_poll_interval_ms(),
            recovery_intervals: default_recovery_intervals(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = AdmissionConfig::default();
        assert_eq!(config.interface_name, "tailscale0");
        assert!((config.cpu_threshold - 0.90).abs() < f64::EPSILON);
        assert_eq!(config.tx_dropped_threshold, 1);
        assert_eq!(config.tx_errors_threshold, 1);
        assert_eq!(config.rx_errors_threshold, 1);
        assert_eq!(config.udp_rcvbuf_errors_threshold, 1);
        assert_eq!(config.udp_sndbuf_errors_threshold, 1);
        assert_eq!(config.poll_interval_ms, 1000);
        assert_eq!(config.recovery_intervals, 3);
    }

    #[test]
    fn test_full_json_config() {
        let json = r#"{
            "interface_name": "wg0",
            "cpu_threshold": 0.80,
            "tx_dropped_threshold": 5,
            "tx_errors_threshold": 10,
            "rx_errors_threshold": 3,
            "udp_rcvbuf_errors_threshold": 2,
            "udp_sndbuf_errors_threshold": 4,
            "poll_interval_ms": 500,
            "recovery_intervals": 5
        }"#;
        let config = AdmissionConfig::from_bytes(json.as_bytes()).unwrap();
        assert_eq!(config.interface_name, "wg0");
        assert!((config.cpu_threshold - 0.80).abs() < f64::EPSILON);
        assert_eq!(config.tx_dropped_threshold, 5);
        assert_eq!(config.tx_errors_threshold, 10);
        assert_eq!(config.rx_errors_threshold, 3);
        assert_eq!(config.udp_rcvbuf_errors_threshold, 2);
        assert_eq!(config.udp_sndbuf_errors_threshold, 4);
        assert_eq!(config.poll_interval_ms, 500);
        assert_eq!(config.recovery_intervals, 5);
    }

    #[test]
    fn test_partial_json_uses_defaults() {
        let json = r#"{"interface_name": "eth0"}"#;
        let config = AdmissionConfig::from_bytes(json.as_bytes()).unwrap();
        assert_eq!(config.interface_name, "eth0");
        assert!((config.cpu_threshold - 0.90).abs() < f64::EPSILON);
        assert_eq!(config.poll_interval_ms, 1000);
        assert_eq!(config.recovery_intervals, 3);
    }

    #[test]
    fn test_empty_bytes_returns_default() {
        let config = AdmissionConfig::from_bytes(&[]).unwrap();
        assert_eq!(config.interface_name, "tailscale0");
        assert!((config.cpu_threshold - 0.90).abs() < f64::EPSILON);
    }

    #[test]
    fn test_invalid_json_returns_error() {
        let result = AdmissionConfig::from_bytes(b"not json");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("invalid JSON"));
    }

    #[test]
    fn test_invalid_utf8_returns_error() {
        let result = AdmissionConfig::from_bytes(&[0xFF, 0xFE]);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("invalid UTF-8"));
    }
}
