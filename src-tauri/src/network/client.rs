use super::ech;
use hyper_util::client::proxy::matcher::Matcher;
use std::error::Error as StdError;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;
use tauri_plugin_http::reqwest::{self, Client, ClientBuilder, NoProxy, Proxy, Url};

const GLOBAL_USER_AGENT: &str = concat!(
    "huoshen80/ReinaManager/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/huoshen80/ReinaManager)"
);

const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 10;
const DEFAULT_TIMEOUT_SECS: u64 = 60;
const LOCAL_PROXY_BYPASS: &str = "localhost,127.0.0.0/8,::1,0.0.0.0,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,169.254.0.0/16,fc00::/7,fe80::/10,.local";

struct HttpClientState {
    client: Client,
    transfer_client: Client,
    bangumi: Client,
    ech: Option<Arc<ech::Pool>>,
    system_proxy: Matcher,
    proxy_url: String,
}

static GLOBAL_HTTP_CLIENT: OnceLock<RwLock<HttpClientState>> = OnceLock::new();

pub(crate) fn format_error_chain(error: &tauri_plugin_http::reqwest::Error) -> String {
    let mut causes = Vec::new();
    let mut source = error.source();
    while let Some(cause) = source {
        causes.push(cause.to_string());
        source = cause.source();
    }
    causes.join(" -> ")
}

pub(crate) fn update_network_config(proxy_url: &str, ech_enabled: bool) -> Result<(), String> {
    let next = build_state(proxy_url, ech_enabled)?;
    let mut guard = http_client()
        .write()
        .map_err(|_| "更新 HTTP 客户端失败".to_string())?;
    *guard = next;
    Ok(())
}

/// 系统代理变化后重建默认 HTTP 客户端。
///
/// 显式代理始终优先。构建完成后会在写锁内再次检查代理模式，避免系统代理
/// 刷新覆盖用户并发保存的新配置。
#[cfg(target_os = "windows")]
pub(super) fn refresh_system_proxy_clients() -> Result<bool, String> {
    let Some(client_state) = GLOBAL_HTTP_CLIENT.get() else {
        // 客户端尚未初始化时无需提前构建；首次使用会读取最新系统代理。
        return Ok(false);
    };

    let ech_enabled = {
        let guard = client_state
            .read()
            .unwrap_or_else(|error| error.into_inner());
        if !guard.proxy_url.is_empty() {
            return Ok(false);
        }
        guard.ech.is_some()
    };
    let next = build_state("", ech_enabled)?;
    let mut guard = client_state
        .write()
        .map_err(|_| "刷新系统代理 HTTP 客户端失败".to_string())?;

    if !guard.proxy_url.is_empty() || guard.ech.is_some() != ech_enabled {
        return Ok(false);
    }

    *guard = next;
    Ok(true)
}

/// 大文件传输专用客户端：不设总超时（由下载引擎的停滞检测负责），并强制
/// HTTP/1.1 —— HTTP/2 会把多个 Range 请求复用到一条 TCP 连接上，使多连接
/// 下载在按连接限速的 CDN 上失去意义。
fn transfer_builder() -> ClientBuilder {
    base_builder()
        .http1_only()
        .read_timeout(Duration::from_secs(DEFAULT_TIMEOUT_SECS))
}

fn base_builder() -> ClientBuilder {
    Client::builder()
        .connect_timeout(Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS))
        .user_agent(GLOBAL_USER_AGENT)
}

pub(super) fn bangumi_builder() -> ClientBuilder {
    base_builder()
        .timeout(Duration::from_secs(15))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
}

fn build_state(proxy_url: &str, ech_enabled: bool) -> Result<HttpClientState, String> {
    let build = |mut builder: ClientBuilder| {
        if !proxy_url.is_empty() {
            let proxy = Proxy::all(proxy_url)
                .map_err(|_| "代理地址无效")?
                .no_proxy(NoProxy::from_string(LOCAL_PROXY_BYPASS));
            builder = builder.proxy(proxy);
        }
        builder
            .build()
            .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))
    };
    Ok(HttpClientState {
        client: build(base_builder().timeout(Duration::from_secs(DEFAULT_TIMEOUT_SECS)))?,
        transfer_client: build(transfer_builder())?,
        bangumi: build(bangumi_builder())?,
        proxy_url: proxy_url.to_owned(),
        system_proxy: Matcher::from_system(),
        ech: ech_enabled.then(Arc::default),
    })
}

fn http_client() -> &'static RwLock<HttpClientState> {
    GLOBAL_HTTP_CLIENT.get_or_init(|| {
        RwLock::new(build_state("", false).expect("failed to build default http clients"))
    })
}

impl HttpClientState {
    fn bangumi_pool(&self, url: &Url) -> Result<Option<Arc<ech::Pool>>, String> {
        if url.scheme() != "https"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || !matches!(url.host_str(), Some("api.bgm.tv" | "bgm.tv"))
        {
            return Err("无效的 Bangumi 请求地址".into());
        }
        if self.ech.is_none() || !self.proxy_url.is_empty() {
            return Ok(None);
        }
        let uri = url
            .origin()
            .ascii_serialization()
            .parse()
            .map_err(|_| "无效的 Bangumi 请求地址")?;
        if self.system_proxy.intercept(&uri).is_some() {
            return Ok(None);
        }
        Ok(self.ech.clone())
    }
}

pub(crate) async fn bangumi_client(url: &Url) -> Result<(Client, bool), String> {
    let pool = {
        let state = http_client().read().unwrap_or_else(|e| e.into_inner());
        match state.bangumi_pool(url)? {
            Some(pool) => pool,
            None => return Ok((state.bangumi.clone(), false)),
        }
    };
    Ok((pool.client().await?, true))
}

pub fn get_client() -> Client {
    http_client()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .client
        .clone()
}

pub(crate) fn metadata_client() -> (Client, String) {
    let guard = http_client()
        .read()
        .unwrap_or_else(|error| error.into_inner());
    (guard.client.clone(), guard.proxy_url.clone())
}

pub fn get_transfer_client() -> Client {
    http_client()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .transfer_client
        .clone()
}

/// 检查当前是否存在生效的代理配置（显式代理或系统代理）。
pub fn has_effective_proxy() -> bool {
    let configured = !http_client()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .proxy_url
        .is_empty();
    #[cfg(target_os = "windows")]
    let configured = configured || super::windows::is_system_proxy_enabled();
    configured
}

/// 获取 Windows 系统代理启用状态（供前端查询）。
#[tauri::command]
pub fn get_system_proxy_status() -> bool {
    #[cfg(target_os = "windows")]
    {
        super::windows::is_system_proxy_enabled()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bangumi_ech_respects_proxy_exceptions_and_official_origins() {
        let api = Url::parse("https://api.bgm.tv/v0/me").unwrap();
        let oauth = Url::parse("https://bgm.tv/oauth/token_status").unwrap();
        let proxy = "http://127.0.0.1:8080";
        let mut state = build_state("", false).unwrap();
        state.system_proxy = Matcher::builder()
            .https(proxy)
            .no("api.bgm.tv")
            .build_lossy();
        assert!(state.bangumi_pool(&api).unwrap().is_none());
        state.ech = Some(Arc::default());
        assert!(state.bangumi_pool(&api).unwrap().is_some());
        assert!(state.bangumi_pool(&oauth).unwrap().is_none());
        state.proxy_url = proxy.to_string();
        assert!(state.bangumi_pool(&api).unwrap().is_none());
        for invalid in [
            "http://api.bgm.tv/",
            "https://api.bgm.tv:8443/",
            "https://api.bgm.tv.example.com/",
            "https://lain.bgm.tv/",
            "https://user@bgm.tv/",
        ] {
            assert!(state.bangumi_pool(&Url::parse(invalid).unwrap()).is_err());
        }
    }
}
