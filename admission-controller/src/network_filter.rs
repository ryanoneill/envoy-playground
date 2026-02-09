use crate::background::BackgroundService;
use crate::config::AdmissionConfig;
use crate::decision::SystemHealth;
use envoy_proxy_dynamic_modules_rust_sdk::*;
use std::sync::Arc;

/// Shared filter configuration for the client-side network filter.
///
/// Created once per Envoy config load, shared across all worker threads.
/// Holds the `BackgroundService` (which is dropped on config teardown)
/// and the shared `SystemHealth` atomics.
pub struct AdmissionNetworkFilterConfig {
    health: Arc<SystemHealth>,
    // Held to keep the background polling thread alive.
    // Dropped when Envoy tears down this filter config.
    _background: BackgroundService,
}

/// Per-connection network filter instance.
///
/// Created on each new TCP connection by a worker thread.
/// Reads the shared `SystemHealth` to decide whether to admit.
pub struct AdmissionNetworkFilter {
    health: Arc<SystemHealth>,
}

/// Create a new network filter config from raw config bytes.
pub fn new_filter_config<ENF: EnvoyNetworkFilter>(
    config: &[u8],
) -> Option<Box<dyn NetworkFilterConfig<ENF>>> {
    let admission_config = match AdmissionConfig::from_bytes(config) {
        Ok(c) => c,
        Err(e) => {
            envoy_log_error!("admission controller: invalid config: {e}");
            return None;
        }
    };

    let config = Arc::new(admission_config);
    let health = Arc::new(SystemHealth::new(config.recovery_intervals));
    let background = BackgroundService::start(Arc::clone(&config), Arc::clone(&health));

    envoy_log_info!(
        "admission controller network filter started: interface={}, cpu_threshold={}",
        config.interface_name,
        config.cpu_threshold
    );

    Some(Box::new(AdmissionNetworkFilterConfig {
        health,
        _background: background,
    }))
}

impl<ENF: EnvoyNetworkFilter> NetworkFilterConfig<ENF> for AdmissionNetworkFilterConfig {
    fn new_network_filter(&self, _envoy: &mut ENF) -> Box<dyn NetworkFilter<ENF>> {
        Box::new(AdmissionNetworkFilter {
            health: Arc::clone(&self.health),
        })
    }
}

impl<ENF: EnvoyNetworkFilter> NetworkFilter<ENF> for AdmissionNetworkFilter {
    fn on_new_connection(
        &mut self,
        envoy_filter: &mut ENF,
    ) -> abi::envoy_dynamic_module_type_on_network_filter_data_status {
        if self.health.should_reject() {
            envoy_log_warn!("admission controller: rejecting TCP connection (system overloaded)");
            envoy_filter.close(
                abi::envoy_dynamic_module_type_network_connection_close_type::NoFlush,
            );
            return abi::envoy_dynamic_module_type_on_network_filter_data_status::StopIteration;
        }
        abi::envoy_dynamic_module_type_on_network_filter_data_status::Continue
    }
}
