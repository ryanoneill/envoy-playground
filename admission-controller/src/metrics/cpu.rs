use super::MetricError;
use std::path::{Path, PathBuf};

/// Accumulated CPU time counters from /proc/stat.
#[derive(Debug, Clone, Default)]
struct CpuCounters {
    total: u64,
    idle: u64,
}

/// Samples CPU utilization by reading /proc/stat and computing deltas.
pub struct CpuSampler {
    proc_stat_path: PathBuf,
    previous: Option<CpuCounters>,
}

impl CpuSampler {
    pub fn new(proc_stat_path: &Path) -> Self {
        Self {
            proc_stat_path: proc_stat_path.to_path_buf(),
            previous: None,
        }
    }

    /// Sample current CPU utilization as a fraction [0.0, 1.0].
    ///
    /// Returns `None` on the first call (no previous sample to compute delta).
    /// Returns `Some(0.0)` if total delta is zero (no CPU time elapsed).
    pub fn sample(&mut self) -> Result<Option<f64>, MetricError> {
        let contents = std::fs::read_to_string(&self.proc_stat_path)?;
        let current = parse_cpu_line(&contents)?;

        let utilization = if let Some(prev) = &self.previous {
            let total_delta = current.total.saturating_sub(prev.total);
            let idle_delta = current.idle.saturating_sub(prev.idle);

            if total_delta == 0 {
                Some(0.0)
            } else {
                let busy = total_delta - idle_delta.min(total_delta);
                Some(busy as f64 / total_delta as f64)
            }
        } else {
            None
        };

        self.previous = Some(current);
        Ok(utilization)
    }
}

/// Parse the aggregate "cpu " line from /proc/stat contents.
///
/// Format: `cpu  user nice system idle iowait irq softirq steal [guest guest_nice]`
///
/// The idle field is at index 3 (0-based after "cpu").
/// Total is the sum of all numeric fields.
fn parse_cpu_line(contents: &str) -> Result<CpuCounters, MetricError> {
    for line in contents.lines() {
        // Match the aggregate "cpu " line (with trailing space), not per-core "cpu0", "cpu1" etc.
        if let Some(rest) = line.strip_prefix("cpu ") {
            let values: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<u64>().ok())
                .collect();

            if values.len() < 4 {
                return Err(MetricError::Parse(
                    "cpu line has fewer than 4 fields".to_string(),
                ));
            }

            let total: u64 = values.iter().sum();
            let idle = values[3]; // idle is the 4th field

            return Ok(CpuCounters { total, idle });
        }
    }
    Err(MetricError::Parse(
        "no aggregate cpu line found in /proc/stat".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    fn write_proc_stat(content: &str) -> NamedTempFile {
        let mut f = NamedTempFile::new().unwrap();
        f.write_all(content.as_bytes()).unwrap();
        f.flush().unwrap();
        f
    }

    #[test]
    fn test_parse_cpu_line_standard() {
        let content = "cpu  10 20 30 40 5 6 7 8\ncpu0 5 10 15 20 2 3 3 4\n";
        let counters = parse_cpu_line(content).unwrap();
        assert_eq!(counters.total, 10 + 20 + 30 + 40 + 5 + 6 + 7 + 8);
        assert_eq!(counters.idle, 40);
    }

    #[test]
    fn test_parse_cpu_line_no_aggregate() {
        let content = "cpu0 10 20 30 40\n";
        assert!(parse_cpu_line(content).is_err());
    }

    #[test]
    fn test_parse_cpu_line_too_few_fields() {
        let content = "cpu  10 20 30\n";
        assert!(parse_cpu_line(content).is_err());
    }

    #[test]
    fn test_first_sample_returns_none() {
        let f = write_proc_stat("cpu  100 200 300 400 50 60 70 80\n");
        let mut sampler = CpuSampler::new(f.path());
        let result = sampler.sample().unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_full_utilization() {
        // First sample: 100 idle out of 200 total
        // Second sample: 100 idle out of 400 total (200 more total, 0 more idle = 100% busy)
        let f = write_proc_stat("cpu  50 50 0 100 0 0 0 0\n");
        let mut sampler = CpuSampler::new(f.path());
        sampler.sample().unwrap(); // first sample

        // Overwrite with new counters: total goes from 200 to 400, idle stays 100
        std::fs::write(f.path(), "cpu  150 50 100 100 0 0 0 0\n").unwrap();
        let util = sampler.sample().unwrap().unwrap();
        assert!((util - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn test_idle_utilization() {
        // First sample: total=200, idle=100
        // Second sample: total=400, idle=300 (all new time is idle)
        let f = write_proc_stat("cpu  50 50 0 100 0 0 0 0\n");
        let mut sampler = CpuSampler::new(f.path());
        sampler.sample().unwrap();

        std::fs::write(f.path(), "cpu  50 50 0 300 0 0 0 0\n").unwrap();
        let util = sampler.sample().unwrap().unwrap();
        assert!((util - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn test_half_utilization() {
        // First sample: total=200, idle=100
        // Second sample: total=400, idle=200 (half busy, half idle)
        let f = write_proc_stat("cpu  50 50 0 100 0 0 0 0\n");
        let mut sampler = CpuSampler::new(f.path());
        sampler.sample().unwrap();

        std::fs::write(f.path(), "cpu  100 50 50 200 0 0 0 0\n").unwrap();
        let util = sampler.sample().unwrap().unwrap();
        assert!((util - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn test_zero_delta_returns_zero() {
        let f = write_proc_stat("cpu  50 50 0 100 0 0 0 0\n");
        let mut sampler = CpuSampler::new(f.path());
        sampler.sample().unwrap();

        // Same values - no time elapsed
        let util = sampler.sample().unwrap().unwrap();
        assert!((util - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn test_missing_file_returns_error() {
        let mut sampler = CpuSampler::new(Path::new("/nonexistent/proc/stat"));
        assert!(sampler.sample().is_err());
    }
}
