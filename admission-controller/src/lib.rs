use envoy_proxy_dynamic_modules_rust_sdk::*;

mod config;
mod decision;
mod background;
mod network_filter;
mod http_filter;
mod metrics;

fn init() -> bool {
    true
}

fn new_http_filter_config<EC: EnvoyHttpFilterConfig, EHF: EnvoyHttpFilter>(
    _envoy_filter_config: &mut EC,
    name: &str,
    config: &[u8],
) -> Option<Box<dyn HttpFilterConfig<EHF>>> {
    match name {
        "admission_http" => http_filter::new_filter_config(config),
        _ => {
            envoy_log_error!("unknown HTTP filter name: {}", name);
            None
        }
    }
}

fn new_network_filter_config<EC: EnvoyNetworkFilterConfig, ENF: EnvoyNetworkFilter>(
    _envoy_filter_config: &mut EC,
    name: &str,
    config: &[u8],
) -> Option<Box<dyn NetworkFilterConfig<ENF>>> {
    match name {
        "admission" => network_filter::new_filter_config(config),
        _ => {
            envoy_log_error!("unknown network filter name: {}", name);
            None
        }
    }
}

declare_all_init_functions!(init, new_http_filter_config, new_network_filter_config);
