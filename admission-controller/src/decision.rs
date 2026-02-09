use crate::config::AdmissionConfig;
use crate::metrics::MetricSnapshot;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Shared health state updated by the background service and read by filters.
///
/// Uses atomics for lock-free access from Envoy worker threads.
pub struct SystemHealth {
    rejecting: AtomicBool,
    recovery_counter: AtomicU32,
    recovery_threshold: u32,
}

impl SystemHealth {
    pub fn new(recovery_threshold: u32) -> Self {
        Self {
            rejecting: AtomicBool::new(false),
            recovery_counter: AtomicU32::new(0),
            recovery_threshold,
        }
    }

    /// Returns true if new connections/requests should be rejected.
    pub fn should_reject(&self) -> bool {
        self.rejecting.load(Ordering::Relaxed)
    }

    /// Update health state based on a new metric snapshot.
    ///
    /// Called by the background polling loop on each interval.
    pub fn update(&self, snapshot: &MetricSnapshot, config: &AdmissionConfig) {
        let overloaded = evaluate_overload(snapshot, config);

        if overloaded {
            self.rejecting.store(true, Ordering::Relaxed);
            self.recovery_counter.store(0, Ordering::Relaxed);
        } else {
            let count = self.recovery_counter.fetch_add(1, Ordering::Relaxed) + 1;
            if count >= self.recovery_threshold {
                self.rejecting.store(false, Ordering::Relaxed);
            }
        }
    }
}

/// Pure function: determines whether any metric exceeds its threshold.
fn evaluate_overload(snapshot: &MetricSnapshot, config: &AdmissionConfig) -> bool {
    snapshot.cpu_utilization > config.cpu_threshold
        || snapshot.tx_dropped_delta >= config.tx_dropped_threshold
        || snapshot.tx_errors_delta >= config.tx_errors_threshold
        || snapshot.rx_errors_delta >= config.rx_errors_threshold
        || snapshot.udp_rcvbuf_errors_delta >= config.udp_rcvbuf_errors_threshold
        || snapshot.udp_sndbuf_errors_delta >= config.udp_sndbuf_errors_threshold
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_config() -> AdmissionConfig {
        AdmissionConfig::default()
    }

    fn healthy_snapshot() -> MetricSnapshot {
        MetricSnapshot {
            cpu_utilization: 0.5,
            tx_dropped_delta: 0,
            tx_errors_delta: 0,
            rx_errors_delta: 0,
            udp_rcvbuf_errors_delta: 0,
            udp_sndbuf_errors_delta: 0,
        }
    }

    #[test]
    fn test_healthy_system_admits() {
        let health = SystemHealth::new(3);
        assert!(!health.should_reject());
    }

    #[test]
    fn test_evaluate_overload_all_healthy() {
        assert!(!evaluate_overload(&healthy_snapshot(), &default_config()));
    }

    #[test]
    fn test_evaluate_overload_cpu_exceeds() {
        let snapshot = MetricSnapshot {
            cpu_utilization: 0.95,
            ..healthy_snapshot()
        };
        assert!(evaluate_overload(&snapshot, &default_config()));
    }

    #[test]
    fn test_evaluate_overload_tx_dropped_exceeds() {
        let snapshot = MetricSnapshot {
            tx_dropped_delta: 1,
            ..healthy_snapshot()
        };
        assert!(evaluate_overload(&snapshot, &default_config()));
    }

    #[test]
    fn test_evaluate_overload_tx_errors_exceeds() {
        let snapshot = MetricSnapshot {
            tx_errors_delta: 1,
            ..healthy_snapshot()
        };
        assert!(evaluate_overload(&snapshot, &default_config()));
    }

    #[test]
    fn test_evaluate_overload_rx_errors_exceeds() {
        let snapshot = MetricSnapshot {
            rx_errors_delta: 1,
            ..healthy_snapshot()
        };
        assert!(evaluate_overload(&snapshot, &default_config()));
    }

    #[test]
    fn test_evaluate_overload_udp_rcvbuf_exceeds() {
        let snapshot = MetricSnapshot {
            udp_rcvbuf_errors_delta: 1,
            ..healthy_snapshot()
        };
        assert!(evaluate_overload(&snapshot, &default_config()));
    }

    #[test]
    fn test_evaluate_overload_udp_sndbuf_exceeds() {
        let snapshot = MetricSnapshot {
            udp_sndbuf_errors_delta: 1,
            ..healthy_snapshot()
        };
        assert!(evaluate_overload(&snapshot, &default_config()));
    }

    #[test]
    fn test_cpu_at_threshold_does_not_reject() {
        let snapshot = MetricSnapshot {
            cpu_utilization: 0.90, // exactly at threshold, not above
            ..healthy_snapshot()
        };
        assert!(!evaluate_overload(&snapshot, &default_config()));
    }

    #[test]
    fn test_overload_sets_rejecting() {
        let health = SystemHealth::new(3);
        let config = default_config();
        let overloaded = MetricSnapshot {
            cpu_utilization: 0.95,
            ..healthy_snapshot()
        };

        health.update(&overloaded, &config);
        assert!(health.should_reject());
    }

    #[test]
    fn test_recovery_requires_n_healthy_intervals() {
        let health = SystemHealth::new(3);
        let config = default_config();
        let healthy = healthy_snapshot();
        let overloaded = MetricSnapshot {
            cpu_utilization: 0.95,
            ..healthy_snapshot()
        };

        // Enter overload
        health.update(&overloaded, &config);
        assert!(health.should_reject());

        // 1 healthy interval - still rejecting
        health.update(&healthy, &config);
        assert!(health.should_reject());

        // 2 healthy intervals - still rejecting
        health.update(&healthy, &config);
        assert!(health.should_reject());

        // 3 healthy intervals - recovered
        health.update(&healthy, &config);
        assert!(!health.should_reject());
    }

    #[test]
    fn test_overload_resets_recovery_counter() {
        let health = SystemHealth::new(3);
        let config = default_config();
        let healthy = healthy_snapshot();
        let overloaded = MetricSnapshot {
            cpu_utilization: 0.95,
            ..healthy_snapshot()
        };

        // Enter overload
        health.update(&overloaded, &config);
        assert!(health.should_reject());

        // 2 healthy intervals
        health.update(&healthy, &config);
        health.update(&healthy, &config);
        assert!(health.should_reject());

        // Overload again - resets recovery counter
        health.update(&overloaded, &config);
        assert!(health.should_reject());

        // Need full 3 healthy intervals again
        health.update(&healthy, &config);
        assert!(health.should_reject());
        health.update(&healthy, &config);
        assert!(health.should_reject());
        health.update(&healthy, &config);
        assert!(!health.should_reject());
    }

    #[test]
    fn test_immediate_rejection_on_overload_transition() {
        let health = SystemHealth::new(3);
        let config = default_config();
        let overloaded = MetricSnapshot {
            tx_dropped_delta: 5,
            ..healthy_snapshot()
        };

        // System is healthy initially
        assert!(!health.should_reject());

        // Single overload update immediately starts rejecting
        health.update(&overloaded, &config);
        assert!(health.should_reject());
    }

    #[test]
    fn test_recovery_threshold_of_one() {
        let health = SystemHealth::new(1);
        let config = default_config();
        let healthy = healthy_snapshot();
        let overloaded = MetricSnapshot {
            cpu_utilization: 0.95,
            ..healthy_snapshot()
        };

        health.update(&overloaded, &config);
        assert!(health.should_reject());

        // Single healthy interval suffices with threshold=1
        health.update(&healthy, &config);
        assert!(!health.should_reject());
    }
}
