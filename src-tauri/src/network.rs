mod client;
mod ech;
mod retry;

pub use retry::send_with_connect_retry;

pub(crate) use client::{
    bangumi_client, format_error_chain, metadata_client, update_network_config,
};
pub(crate) use ech::ECH_READ_TIMEOUT;

#[cfg(target_os = "windows")]
mod windows;

pub use client::{get_client, get_system_proxy_status, get_transfer_client, has_effective_proxy};

#[cfg(target_os = "windows")]
pub use windows::{SystemProxyMonitor, start_system_proxy_monitor};
