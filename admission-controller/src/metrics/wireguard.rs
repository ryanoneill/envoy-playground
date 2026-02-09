use super::MetricError;
use std::path::{Path, PathBuf};

/// Raw counters read from sysfs network interface statistics.
#[derive(Debug, Clone, Default)]
struct WireguardCounters {
    tx_dropped: u64,
    tx_errors: u64,
    rx_errors: u64,
}

/// Delta values computed between two samples.
#[derive(Debug, Clone, Default)]
pub struct WireguardDeltas {
    pub tx_dropped: u64,
    pub tx_errors: u64,
    pub rx_errors: u64,
}

/// Samples WireGuard interface statistics from sysfs and computes deltas.
///
/// Reads from `/sys/class/net/<interface>/statistics/{tx_dropped,tx_errors,rx_errors}`.
pub struct WireguardSampler {
    stats_dir: PathBuf,
    previous: Option<WireguardCounters>,
}

impl WireguardSampler {
    /// Create a new sampler for the given sysfs statistics directory.
    ///
    /// The path should be `/sys/class/net/<interface>/statistics` or equivalent
    /// for testing with temp directories.
    pub fn new(stats_dir: &Path) -> Self {
        Self {
            stats_dir: stats_dir.to_path_buf(),
            previous: None,
        }
    }

    /// Sample current WireGuard deltas.
    ///
    /// Returns `None` on the first call (no previous sample for delta).
    pub fn sample(&mut self) -> Result<Option<WireguardDeltas>, MetricError> {
        let current = WireguardCounters {
            tx_dropped: read_stat_file(&self.stats_dir.join("tx_dropped"))?,
            tx_errors: read_stat_file(&self.stats_dir.join("tx_errors"))?,
            rx_errors: read_stat_file(&self.stats_dir.join("rx_errors"))?,
        };

        let deltas = self.previous.as_ref().map(|prev| WireguardDeltas {
            tx_dropped: current.tx_dropped.saturating_sub(prev.tx_dropped),
            tx_errors: current.tx_errors.saturating_sub(prev.tx_errors),
            rx_errors: current.rx_errors.saturating_sub(prev.rx_errors),
        });

        self.previous = Some(current);
        Ok(deltas)
    }
}

/// Read a single counter value from a sysfs statistics file.
///
/// These files contain a single integer followed by a newline.
fn read_stat_file(path: &Path) -> Result<u64, MetricError> {
    let contents = std::fs::read_to_string(path)?;
    contents
        .trim()
        .parse::<u64>()
        .map_err(|e| MetricError::Parse(format!("failed to parse {}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn create_stats_dir(tx_dropped: u64, tx_errors: u64, rx_errors: u64) -> TempDir {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("tx_dropped"), format!("{tx_dropped}\n")).unwrap();
        fs::write(dir.path().join("tx_errors"), format!("{tx_errors}\n")).unwrap();
        fs::write(dir.path().join("rx_errors"), format!("{rx_errors}\n")).unwrap();
        dir
    }

    fn update_stats(dir: &Path, tx_dropped: u64, tx_errors: u64, rx_errors: u64) {
        fs::write(dir.join("tx_dropped"), format!("{tx_dropped}\n")).unwrap();
        fs::write(dir.join("tx_errors"), format!("{tx_errors}\n")).unwrap();
        fs::write(dir.join("rx_errors"), format!("{rx_errors}\n")).unwrap();
    }

    #[test]
    fn test_first_sample_returns_none() {
        let dir = create_stats_dir(0, 0, 0);
        let mut sampler = WireguardSampler::new(dir.path());
        assert!(sampler.sample().unwrap().is_none());
    }

    #[test]
    fn test_zero_deltas() {
        let dir = create_stats_dir(10, 5, 3);
        let mut sampler = WireguardSampler::new(dir.path());
        sampler.sample().unwrap(); // first sample

        let deltas = sampler.sample().unwrap().unwrap();
        assert_eq!(deltas.tx_dropped, 0);
        assert_eq!(deltas.tx_errors, 0);
        assert_eq!(deltas.rx_errors, 0);
    }

    #[test]
    fn test_nonzero_deltas() {
        let dir = create_stats_dir(10, 5, 3);
        let mut sampler = WireguardSampler::new(dir.path());
        sampler.sample().unwrap();

        update_stats(dir.path(), 15, 7, 4);
        let deltas = sampler.sample().unwrap().unwrap();
        assert_eq!(deltas.tx_dropped, 5);
        assert_eq!(deltas.tx_errors, 2);
        assert_eq!(deltas.rx_errors, 1);
    }

    #[test]
    fn test_counter_wrap_handled_by_saturating_sub() {
        let dir = create_stats_dir(100, 50, 30);
        let mut sampler = WireguardSampler::new(dir.path());
        sampler.sample().unwrap();

        // Simulate counter reset (lower values)
        update_stats(dir.path(), 5, 2, 1);
        let deltas = sampler.sample().unwrap().unwrap();
        assert_eq!(deltas.tx_dropped, 0);
        assert_eq!(deltas.tx_errors, 0);
        assert_eq!(deltas.rx_errors, 0);
    }

    #[test]
    fn test_missing_interface_returns_error() {
        let mut sampler = WireguardSampler::new(Path::new("/nonexistent/stats"));
        assert!(sampler.sample().is_err());
    }

    #[test]
    fn test_read_stat_file_with_newline() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("counter"), "42\n").unwrap();
        assert_eq!(read_stat_file(&dir.path().join("counter")).unwrap(), 42);
    }

    #[test]
    fn test_read_stat_file_without_newline() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("counter"), "42").unwrap();
        assert_eq!(read_stat_file(&dir.path().join("counter")).unwrap(), 42);
    }

    #[test]
    fn test_read_stat_file_invalid_content() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("counter"), "not_a_number\n").unwrap();
        assert!(read_stat_file(&dir.path().join("counter")).is_err());
    }
}
