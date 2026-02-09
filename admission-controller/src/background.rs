use crate::config::AdmissionConfig;
use crate::decision::SystemHealth;
use crate::metrics::cpu::CpuSampler;
use crate::metrics::udp::UdpSampler;
use crate::metrics::wireguard::WireguardSampler;
use crate::metrics::MetricSnapshot;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use tokio::sync::oneshot;

/// Background metric polling service.
///
/// Spawns a dedicated OS thread running a tokio runtime that periodically polls
/// system metrics and updates the shared `SystemHealth` state.
///
/// The `Mutex<Option<oneshot::Sender>>` pattern ensures `Sync` compliance without
/// `unsafe impl Sync`. The Mutex is only locked once during `Drop` — zero cost
/// in the hot path.
pub struct BackgroundService {
    shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    join_handle: Mutex<Option<JoinHandle<()>>>,
}

impl BackgroundService {
    /// Start the background polling service.
    ///
    /// Returns immediately. The background thread will poll metrics at
    /// `config.poll_interval_ms` and update `health` atomics.
    pub fn start(config: Arc<AdmissionConfig>, health: Arc<SystemHealth>) -> Self {
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let join_handle = std::thread::Builder::new()
            .name("admission-metrics".to_string())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("failed to build tokio runtime");

                rt.block_on(polling_loop(config, health, shutdown_rx));
            })
            .expect("failed to spawn metrics thread");

        Self {
            shutdown_tx: Mutex::new(Some(shutdown_tx)),
            join_handle: Mutex::new(Some(join_handle)),
        }
    }
}

impl Drop for BackgroundService {
    fn drop(&mut self) {
        // Signal shutdown
        if let Ok(mut guard) = self.shutdown_tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(());
            }
        }
        // Wait for thread to finish
        if let Ok(mut guard) = self.join_handle.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

async fn polling_loop(
    config: Arc<AdmissionConfig>,
    health: Arc<SystemHealth>,
    mut shutdown_rx: oneshot::Receiver<()>,
) {
    let proc_stat_path = Path::new("/proc/stat");
    let snmp_path = Path::new("/proc/net/snmp");
    let stats_dir = Path::new("/sys/class/net")
        .join(&config.interface_name)
        .join("statistics");

    let mut cpu_sampler = CpuSampler::new(proc_stat_path);
    let mut wg_sampler = WireguardSampler::new(&stats_dir);
    let mut udp_sampler = UdpSampler::new(snmp_path);

    let interval = tokio::time::Duration::from_millis(config.poll_interval_ms);
    let mut ticker = tokio::time::interval(interval);

    // Take the first sample to establish baselines (deltas require two samples)
    let _ = cpu_sampler.sample();
    let _ = wg_sampler.sample();
    let _ = udp_sampler.sample();
    ticker.tick().await; // consume the first immediate tick

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let snapshot = collect_snapshot(&mut cpu_sampler, &mut wg_sampler, &mut udp_sampler);
                health.update(&snapshot, &config);
            }
            _ = &mut shutdown_rx => {
                break;
            }
        }
    }
}

fn collect_snapshot(
    cpu_sampler: &mut CpuSampler,
    wg_sampler: &mut WireguardSampler,
    udp_sampler: &mut UdpSampler,
) -> MetricSnapshot {
    let cpu_utilization = cpu_sampler
        .sample()
        .ok()
        .flatten()
        .unwrap_or(0.0);

    let (tx_dropped_delta, tx_errors_delta, rx_errors_delta) = wg_sampler
        .sample()
        .ok()
        .flatten()
        .map(|d| (d.tx_dropped, d.tx_errors, d.rx_errors))
        .unwrap_or((0, 0, 0));

    let (udp_rcvbuf_errors_delta, udp_sndbuf_errors_delta) = udp_sampler
        .sample()
        .ok()
        .flatten()
        .map(|d| (d.rcvbuf_errors, d.sndbuf_errors))
        .unwrap_or((0, 0));

    MetricSnapshot {
        cpu_utilization,
        tx_dropped_delta,
        tx_errors_delta,
        rx_errors_delta,
        udp_rcvbuf_errors_delta,
        udp_sndbuf_errors_delta,
    }
}
