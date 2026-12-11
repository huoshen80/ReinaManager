mod client;
mod retry;

pub use retry::send_with_connect_retry;

pub(crate) use client::{ProxyConfig, format_error_chain, metadata_client};

#[cfg(target_os = "windows")]
mod windows;

pub use client::{
    get_client, get_system_proxy_status, get_transfer_client, has_effective_proxy,
    update_proxy_config,
};

#[cfg(target_os = "windows")]
pub use windows::{SystemProxyMonitor, start_system_proxy_monitor};
