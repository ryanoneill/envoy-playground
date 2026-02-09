pub mod cpu;
pub mod udp;
pub mod wireguard;

/// A snapshot of all metrics collected in a single poll interval.
#[derive(Debug, Clone, Default)]
pub struct MetricSnapshot {
    pub cpu_utilization: f64,
    pub tx_dropped_delta: u64,
    pub tx_errors_delta: u64,
    pub rx_errors_delta: u64,
    pub udp_rcvbuf_errors_delta: u64,
    pub udp_sndbuf_errors_delta: u64,
}

/// Errors that can occur during metric collection.
#[derive(Debug)]
pub enum MetricError {
    Io(std::io::Error),
    Parse(String),
}

impl std::fmt::Display for MetricError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MetricError::Io(e) => write!(f, "I/O error: {e}"),
            MetricError::Parse(msg) => write!(f, "parse error: {msg}"),
        }
    }
}

impl From<std::io::Error> for MetricError {
    fn from(e: std::io::Error) -> Self {
        MetricError::Io(e)
    }
}
