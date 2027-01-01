use std::net::SocketAddr;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hickory_proto::op::{Message, MessageType, OpCode, Query, ResponseCode};
use hickory_proto::rr::{Name, RData, RecordType, rdata::svcb::SvcParamValue};
use rustls::{ClientConfig, RootCertStore, client::EchConfig, crypto::aws_lc_rs};
use tauri_plugin_http::reqwest::Client;
use tokio::sync::Mutex;

use super::client::bangumi_builder;

// Bangumi 没有发布 ech 参数。仅借用 Cloudflare 的共享配置，证书仍按原始 URL 校验。
const CONFIG_HOST: &str = "crypto.cloudflare.com.";
const NODES: [[u8; 4]; 3] = [[104, 26, 8, 23], [104, 26, 9, 23], [172, 67, 73, 67]];
pub(crate) const ECH_READ_TIMEOUT: Duration = Duration::from_secs(40);

struct Entry {
    expires: Instant,
    client: Result<Client, String>,
}

#[derive(Default)]
pub(super) struct Pool(Mutex<Option<Entry>>);

impl Pool {
    pub async fn client(&self) -> Result<Client, String> {
        self.get_or_refresh(build).await
    }

    async fn get_or_refresh(
        &self,
        refresh: impl AsyncFnOnce() -> Result<(Client, u32), String>,
    ) -> Result<Client, String> {
        // 两个域名共用一条 HTTPS 记录，互斥区只覆盖配置更新，不覆盖业务请求。
        let mut cached = self.0.lock().await;
        if let Some(entry) = cached
            .as_ref()
            .filter(|entry| entry.expires > Instant::now())
        {
            return entry.client.clone();
        }
        let (client, ttl) = match refresh().await {
            Ok((client, ttl)) => (Ok(client), ttl),
            Err(error) => (Err(error), 5),
        };
        *cached = Some(Entry {
            expires: Instant::now() + Duration::from_secs(ttl.into()),
            client: client.clone(),
        });
        client
    }
}

fn config(message: &Message, query: &Query) -> Result<(EchConfig, u32), String> {
    if message.metadata.message_type != MessageType::Response
        || message.metadata.truncation
        || message.metadata.response_code != ResponseCode::NoError
        || message.queries != std::slice::from_ref(query)
    {
        return Err("AliDNS 返回了无效的 HTTPS 记录".into());
    }
    for record in &message.answers {
        let RData::HTTPS(service) = &record.data else {
            continue;
        };
        if &record.name != query.name()
            || service.svc_priority == 0
            || !service.target_name.is_root()
        {
            continue;
        }
        for (_, param) in &service.svc_params {
            if let SvcParamValue::EchConfigList(list) = param
                && let Ok(ech) = EchConfig::new(
                    list.0.as_slice().into(),
                    aws_lc_rs::hpke::ALL_SUPPORTED_SUITES,
                )
            {
                return Ok((ech, record.ttl));
            }
        }
    }
    Err("AliDNS 未返回可用的 Cloudflare ECH 配置".into())
}

async fn build() -> Result<(Client, u32), String> {
    let query = Query::query(Name::from_ascii(CONFIG_HOST).unwrap(), RecordType::HTTPS);
    let mut request = Message::new(0, MessageType::Query, OpCode::Query);
    request.metadata.recursion_desired = true;
    let wire = request
        .add_query(query.clone())
        .to_vec()
        .map_err(|_| "生成 ECH 查询失败")?;
    let response = bangumi_builder()
        .no_proxy()
        .build()
        .map_err(|_| "创建 DoH 客户端失败")?
        .get("https://dns.alidns.com/dns-query")
        .query(&[("dns", URL_SAFE_NO_PAD.encode(wire))])
        .header("Accept", "application/dns-message")
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| "无法连接 AliDNS 获取 ECH 配置")?;
    if !response.status().is_success() {
        return Err(format!("AliDNS 请求失败 (HTTP {})", response.status()));
    }
    let bytes = response.bytes().await.map_err(|_| "读取 AliDNS 响应失败")?;
    let message = Message::from_vec(&bytes).map_err(|_| "解析 AliDNS 响应失败")?;
    let (ech, ttl) = config(&message, &query)?;
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // with_ech 强制 TLS 1.3，rustls 在 ECH 被拒绝时终止握手，不发送 HTTP 数据。
    let tls = ClientConfig::builder_with_provider(aws_lc_rs::default_provider().into())
        .with_ech(ech.into())
        .map_err(|_| "创建 ECH 配置失败")?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let nodes = NODES.map(|ip| SocketAddr::from((ip, 443)));
    let client = bangumi_builder()
        .no_proxy()
        // 部分 Cloudflare 节点的 HTTP/2 搜索请求会长时间无响应。
        .http1_only()
        .timeout(ECH_READ_TIMEOUT)
        .use_preconfigured_tls(tls)
        .resolve_to_addrs("api.bgm.tv", &nodes)
        .resolve_to_addrs("bgm.tv", &nodes)
        .build()
        .map_err(|_| "创建 Bangumi ECH 客户端失败")?;
    Ok((client, ttl))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrent_refresh_is_shared_and_expiry_never_falls_back() {
        let pool = Pool::default();
        let calls = std::cell::Cell::new(0);
        let refresh = async || {
            calls.set(calls.get() + 1);
            tokio::task::yield_now().await;
            Ok((bangumi_builder().no_proxy().build().unwrap(), 60))
        };
        let (a, b) = tokio::join!(pool.get_or_refresh(refresh), pool.get_or_refresh(refresh));
        assert!(a.is_ok() && b.is_ok());
        assert_eq!(calls.get(), 1);
        pool.0.lock().await.as_mut().unwrap().expires = Instant::now();
        let result = pool.get_or_refresh(async || Err("配置已失效".into())).await;
        assert!(result.is_err());
        assert!(pool.get_or_refresh(refresh).await.is_err());
        assert_eq!(calls.get(), 1);
    }

    #[tokio::test]
    #[ignore = "需要直连 AliDNS 和 Bangumi，仅使用匿名请求"]
    async fn live_bangumi_ech() {
        let pool = Pool::default();
        let client = pool.client().await.unwrap();
        let reply = client
            .get("https://api.bgm.tv/v0/subjects/8")
            .send()
            .await
            .unwrap();
        assert!(reply.status().is_success(), "{}", reply.status());
        let body: serde_json::Value = serde_json::from_str(&reply.text().await.unwrap()).unwrap();
        assert_eq!(body["id"], 8);
        let reply = client
            .post("https://api.bgm.tv/v0/search/subjects?limit=1")
            .header("Content-Type", "application/json")
            .body(r#"{"keyword":"CLANNAD","filter":{"type":[4]}}"#)
            .send()
            .await
            .unwrap();
        assert!(reply.status().is_success(), "搜索失败 {}", reply.status());
        let body: serde_json::Value = serde_json::from_str(&reply.text().await.unwrap()).unwrap();
        assert!(body["data"][0]["id"].is_number());
        let reply = client
            .post("https://bgm.tv/oauth/token_status")
            .body("null")
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status(), 401);
        let reply = client
            .post("https://bgm.tv/oauth/access_token")
            .header("Content-Type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert!(
            matches!(reply.status().as_u16(), 400 | 401),
            "OAuth 返回 {}",
            reply.status()
        );
    }
}
