use super::MetricError;
use std::path::{Path, PathBuf};

/// Raw UDP error counters from /proc/net/snmp.
#[derive(Debug, Clone, Default)]
struct UdpCounters {
    rcvbuf_errors: u64,
    sndbuf_errors: u64,
}

/// Delta values computed between two samples.
#[derive(Debug, Clone, Default)]
pub struct UdpDeltas {
    pub rcvbuf_errors: u64,
    pub sndbuf_errors: u64,
}

/// Samples UDP buffer error counters from /proc/net/snmp and computes deltas.
///
/// The /proc/net/snmp file has pairs of header+value lines per protocol.
/// The UDP section looks like:
/// ```text
/// Udp: InDatagrams NoPorts InErrors OutDatagrams RcvbufErrors SndbufErrors ...
/// Udp: 1234         0       0        5678         0            0           ...
/// ```
pub struct UdpSampler {
    snmp_path: PathBuf,
    previous: Option<UdpCounters>,
}

impl UdpSampler {
    pub fn new(snmp_path: &Path) -> Self {
        Self {
            snmp_path: snmp_path.to_path_buf(),
            previous: None,
        }
    }

    /// Sample current UDP error deltas.
    ///
    /// Returns `None` on the first call (no previous sample for delta).
    pub fn sample(&mut self) -> Result<Option<UdpDeltas>, MetricError> {
        let contents = std::fs::read_to_string(&self.snmp_path)?;
        let current = parse_udp_counters(&contents)?;

        let deltas = self.previous.as_ref().map(|prev| UdpDeltas {
            rcvbuf_errors: current.rcvbuf_errors.saturating_sub(prev.rcvbuf_errors),
            sndbuf_errors: current.sndbuf_errors.saturating_sub(prev.sndbuf_errors),
        });

        self.previous = Some(current);
        Ok(deltas)
    }
}

/// Parse UDP RcvbufErrors and SndbufErrors from /proc/net/snmp contents.
///
/// The format has pairs of lines: a header line and a values line, both starting
/// with the protocol name. We need the "Udp:" header line to find column indices,
/// then the corresponding "Udp:" values line to extract the numbers.
fn parse_udp_counters(contents: &str) -> Result<UdpCounters, MetricError> {
    let lines: Vec<&str> = contents.lines().collect();

    // Find the UDP header line and the immediately following values line
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("Udp:") && i + 1 < lines.len() {
            let header_fields: Vec<&str> = line.split_whitespace().collect();
            let value_line = lines[i + 1];

            if !value_line.starts_with("Udp:") {
                continue;
            }

            let value_fields: Vec<&str> = value_line.split_whitespace().collect();

            let rcvbuf_idx = header_fields
                .iter()
                .position(|&f| f == "RcvbufErrors")
                .ok_or_else(|| {
                    MetricError::Parse("RcvbufErrors column not found in UDP header".to_string())
                })?;

            let sndbuf_idx = header_fields
                .iter()
                .position(|&f| f == "SndbufErrors")
                .ok_or_else(|| {
                    MetricError::Parse("SndbufErrors column not found in UDP header".to_string())
                })?;

            if rcvbuf_idx >= value_fields.len() || sndbuf_idx >= value_fields.len() {
                return Err(MetricError::Parse(
                    "UDP value line has fewer fields than header".to_string(),
                ));
            }

            let rcvbuf_errors = value_fields[rcvbuf_idx].parse::<u64>().map_err(|e| {
                MetricError::Parse(format!("failed to parse RcvbufErrors: {e}"))
            })?;

            let sndbuf_errors = value_fields[sndbuf_idx].parse::<u64>().map_err(|e| {
                MetricError::Parse(format!("failed to parse SndbufErrors: {e}"))
            })?;

            return Ok(UdpCounters {
                rcvbuf_errors,
                sndbuf_errors,
            });
        }
    }

    Err(MetricError::Parse(
        "no UDP section found in /proc/net/snmp".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    const SAMPLE_SNMP: &str = "\
Ip: Forwarding DefaultTTL InReceives InHdrErrors
Ip: 1 64 1000 0
Tcp: RtoAlgorithm RtoMin RtoMax MaxConn
Tcp: 1 200 120000 -1
Udp: InDatagrams NoPorts InErrors OutDatagrams RcvbufErrors SndbufErrors InCsumErrors IgnoredMulti MemErrors
Udp: 5000 10 0 3000 42 7 0 0 0
";

    fn write_snmp(content: &str) -> NamedTempFile {
        let mut f = NamedTempFile::new().unwrap();
        f.write_all(content.as_bytes()).unwrap();
        f.flush().unwrap();
        f
    }

    #[test]
    fn test_parse_udp_counters() {
        let counters = parse_udp_counters(SAMPLE_SNMP).unwrap();
        assert_eq!(counters.rcvbuf_errors, 42);
        assert_eq!(counters.sndbuf_errors, 7);
    }

    #[test]
    fn test_parse_no_udp_section() {
        let content = "Ip: Forwarding\nIp: 1\nTcp: RtoAlgorithm\nTcp: 1\n";
        assert!(parse_udp_counters(content).is_err());
    }

    #[test]
    fn test_parse_missing_rcvbuf_column() {
        let content = "\
Udp: InDatagrams NoPorts InErrors OutDatagrams SndbufErrors
Udp: 5000 10 0 3000 7
";
        let result = parse_udp_counters(content);
        assert!(result.is_err());
        let err = format!("{}", result.unwrap_err());
        assert!(err.contains("RcvbufErrors"));
    }

    #[test]
    fn test_first_sample_returns_none() {
        let f = write_snmp(SAMPLE_SNMP);
        let mut sampler = UdpSampler::new(f.path());
        assert!(sampler.sample().unwrap().is_none());
    }

    #[test]
    fn test_zero_deltas() {
        let f = write_snmp(SAMPLE_SNMP);
        let mut sampler = UdpSampler::new(f.path());
        sampler.sample().unwrap(); // first sample

        let deltas = sampler.sample().unwrap().unwrap();
        assert_eq!(deltas.rcvbuf_errors, 0);
        assert_eq!(deltas.sndbuf_errors, 0);
    }

    #[test]
    fn test_nonzero_deltas() {
        let f = write_snmp(SAMPLE_SNMP);
        let mut sampler = UdpSampler::new(f.path());
        sampler.sample().unwrap();

        let updated = SAMPLE_SNMP.replace("42 7", "50 12");
        std::fs::write(f.path(), updated).unwrap();

        let deltas = sampler.sample().unwrap().unwrap();
        assert_eq!(deltas.rcvbuf_errors, 8);
        assert_eq!(deltas.sndbuf_errors, 5);
    }

    #[test]
    fn test_missing_file_returns_error() {
        let mut sampler = UdpSampler::new(Path::new("/nonexistent/proc/net/snmp"));
        assert!(sampler.sample().is_err());
    }
}
