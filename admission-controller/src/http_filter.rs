use crate::background::BackgroundService;
use crate::config::AdmissionConfig;
use crate::decision::SystemHealth;
use envoy_proxy_dynamic_modules_rust_sdk::*;
use std::sync::Arc;

/// Shared filter configuration for the server-side HTTP filter.
///
/// Created once per Envoy config load, shared across all worker threads.
pub struct AdmissionHttpFilterConfig {
    health: Arc<SystemHealth>,
    _background: BackgroundService,
}

/// Per-request HTTP filter instance.
///
/// Created on each new HTTP stream by a worker thread.
pub struct AdmissionHttpFilter {
    health: Arc<SystemHealth>,
}

/// Create a new HTTP filter config from raw config bytes.
pub fn new_filter_config<EHF: EnvoyHttpFilter>(
    config: &[u8],
) -> Option<Box<dyn HttpFilterConfig<EHF>>> {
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
        "admission controller HTTP filter started: interface={}, cpu_threshold={}",
        config.interface_name,
        config.cpu_threshold
    );

    Some(Box::new(AdmissionHttpFilterConfig {
        health,
        _background: background,
    }))
}

impl<EHF: EnvoyHttpFilter> HttpFilterConfig<EHF> for AdmissionHttpFilterConfig {
    fn new_http_filter(&self, _envoy: &mut EHF) -> Box<dyn HttpFilter<EHF>> {
        Box::new(AdmissionHttpFilter {
            health: Arc::clone(&self.health),
        })
    }
}

impl<EHF: EnvoyHttpFilter> HttpFilter<EHF> for AdmissionHttpFilter {
    fn on_request_headers(
        &mut self,
        envoy_filter: &mut EHF,
        _end_of_stream: bool,
    ) -> abi::envoy_dynamic_module_type_on_http_filter_request_headers_status {
        if self.health.should_reject() {
            envoy_log_warn!(
                "admission controller: rejecting HTTP request with 503 (system overloaded)"
            );
            envoy_filter.send_response(
                503,
                vec![("content-type", b"text/plain")],
                Some(b"service temporarily unavailable: system overloaded\n"),
                Some("admission_controller_overloaded"),
            );
            return abi::envoy_dynamic_module_type_on_http_filter_request_headers_status::StopIteration;
        }
        abi::envoy_dynamic_module_type_on_http_filter_request_headers_status::Continue
    }
}
