use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tauri_plugin_http::reqwest::{Client, Method, StatusCode, Url, header};
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::provider::Source;

pub(crate) type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Serialize)]
pub(crate) struct Error {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub code: &'static str,
    pub message: String,
    pub status: Option<u16>,
    pub host: Option<String>,
    pub rate_limit: Option<Box<RateLimit>>,
    #[serde(skip)]
    transient: bool,
    #[serde(skip)]
    pub body: Option<Box<Value>>,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            source: None,
            code,
            message: message.into(),
            status: None,
            host: None,
            rate_limit: None,
            transient: false,
            body: None,
        }
    }

    pub fn parse(message: impl Into<String>) -> Self {
        Self::new("http_response_parse_failed", message)
    }

    pub fn invalid_id() -> Self {
        Self::new("invalid_game_id", "来源作品 ID 无效")
    }

    pub fn not_found() -> Self {
        Self::new("metadata_not_found", "未找到作品元数据")
    }
}

#[derive(Clone)]
pub(crate) struct Request {
    pub method: Method,
    pub url: Url,
    pub body: Option<Value>,
    pub headers: Vec<(&'static str, String)>,
    retry_transient: bool,
    rate_limited: bool,
}

impl Request {
    pub fn get(url: impl AsRef<str>) -> Result<Self> {
        Self::new(Method::GET, url, None)
    }

    pub fn post(url: impl AsRef<str>, body: Value) -> Result<Self> {
        Self::new(Method::POST, url, Some(body))
    }

    pub fn put(url: impl AsRef<str>, body: Value) -> Result<Self> {
        Self::new(Method::PUT, url, Some(body))
    }

    pub fn patch(url: impl AsRef<str>, body: Value) -> Result<Self> {
        Self::new(Method::PATCH, url, Some(body))
    }

    pub fn mutation(mut self) -> Self {
        self.retry_transient = false;
        self
    }

    pub fn unmetered(mut self) -> Self {
        self.rate_limited = false;
        self
    }

    fn budget(&self, ech: bool, remaining: Option<Duration>) -> Duration {
        remaining.unwrap_or(if ech && self.rate_limited && self.retry_transient {
            crate::network::ECH_READ_TIMEOUT
        } else {
            ATTEMPT_BUDGET
        })
    }

    pub fn path_segment(mut self, value: &str) -> Result<Self> {
        if value == "." || value == ".." || value.is_empty() {
            return Err(Error::invalid_id());
        }
        self.url
            .path_segments_mut()
            .map_err(|_| Error::invalid_id())?
            .push(value);
        Ok(self)
    }

    fn new(method: Method, url: impl AsRef<str>, body: Option<Value>) -> Result<Self> {
        let url = Url::parse(url.as_ref()).map_err(|error| Error::parse(error.to_string()))?;
        let retry_transient = method == Method::GET || method == Method::POST;
        Ok(Self {
            method,
            url,
            body,
            headers: Vec::new(),
            retry_transient,
            rate_limited: true,
        })
    }

    pub fn params(mut self, values: &[(&str, &str)]) -> Self {
        self.url
            .query_pairs_mut()
            .extend_pairs(values.iter().copied());
        self
    }

    pub fn header(mut self, key: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((key, value.into()));
        self
    }

    pub fn bearer(self, token: Option<&str>) -> Self {
        match token.filter(|token| !token.is_empty()) {
            Some(token) => self.header("Authorization", format!("Bearer {token}")),
            None => self,
        }
    }
}

#[async_trait]
pub(crate) trait Transport: Send + Sync {
    async fn send(&self, request: Request) -> Result<String>;
}

const ATTEMPT_BUDGET: Duration = Duration::from_secs(15);
const AUTO_WAIT_BUDGET: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize)]
pub(crate) struct RateLimit {
    reason: &'static str,
    status: &'static str,
    retry_at: Option<u64>,
    retry_at_source: Option<&'static str>,
}

#[derive(Clone, Copy)]
struct Policy {
    interval: Duration,
    backoff: Duration,
    max_backoff: Duration,
    max_retries: u8,
}

impl Policy {
    fn for_source(source: Source, authenticated: bool) -> Self {
        let (interval, backoff, max_backoff, max_retries) = match source {
            Source::Bgm => (250, 3600, 3600, 0),
            Source::Vndb => (1600, 30, 300, 2),
            Source::Hikarinagi => (250, 60, 120, 2),
            Source::Ymgal => (500, 60, 60, 1),
            Source::Kun => (if authenticated { 400 } else { 800 }, 60, 60, 2),
            Source::Dlsite => (600, 0, 0, 0),
            Source::Erogamescape => (3000, 0, 0, 0),
        };
        Self {
            interval: Duration::from_millis(interval),
            backoff: Duration::from_secs(backoff),
            max_backoff: Duration::from_secs(max_backoff),
            max_retries,
        }
    }
}

#[derive(Default)]
struct Quota {
    generation: u64,
    consecutive: u32,
    deadline: Option<Instant>,
    suspended: bool,
    last_limit: Option<RateLimit>,
    active: Arc<AtomicUsize>,
}

#[derive(Default)]
struct Queue {
    next_start: Option<Instant>,
    quotas: HashMap<[u8; 32], Quota>,
}

#[derive(Default)]
struct SourceQueue {
    state: parking_lot::Mutex<Queue>,
    serial: Mutex<()>,
}

struct Ticket {
    generation: u64,
    active: Arc<AtomicUsize>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Quota {
    fn ticket(&mut self) -> Ticket {
        // 没有恢复时间时，旧任务全部结束后只允许新发起的请求探测。
        let active = self.active.fetch_add(1, Ordering::AcqRel);
        if active == 0 && self.deadline.is_none() {
            self.suspended = false;
        }
        Ticket {
            generation: self.generation,
            active: self.active.clone(),
        }
    }

    fn record_limit(
        &mut self,
        policy: Policy,
        reason: &'static str,
        server: Option<(Duration, &'static str)>,
        retries: u8,
        remaining: Duration,
    ) -> std::result::Result<(), RateLimit> {
        self.consecutive = self.consecutive.saturating_add(1);
        let (wait, basis) = match server {
            Some((wait, basis)) => (wait.saturating_add(Duration::from_secs(1)), Some(basis)),
            None if reason == "quota_exhausted" => (Duration::ZERO, None),
            None => {
                let multiplier = 1_u32 << self.consecutive.saturating_sub(1).min(31);
                let wait = policy
                    .backoff
                    .saturating_mul(multiplier)
                    .min(policy.max_backoff);
                (wait, (!wait.is_zero()).then_some("estimate"))
            }
        };
        self.deadline = (!wait.is_zero())
            .then(|| Instant::now().checked_add(wait))
            .flatten();
        let retry_at = (!wait.is_zero())
            .then(|| {
                SystemTime::now()
                    .checked_add(wait)?
                    .duration_since(UNIX_EPOCH)
                    .ok()?
                    .as_millis()
                    .try_into()
                    .ok()
            })
            .flatten();
        let exhausted = retries >= policy.max_retries;
        let retry = !exhausted && reason != "quota_exhausted" && wait <= remaining;
        let status = match (retry, exhausted, reason) {
            (true, _, _) => "retrying",
            (false, true, "rate_limited") if policy.max_retries > 0 => "retry_exhausted",
            _ => "stopped",
        };
        let info = RateLimit {
            reason,
            status,
            retry_at,
            retry_at_source: basis,
        };
        self.last_limit = Some(info.clone());
        if retry {
            return Ok(());
        }
        self.suspended = !wait.is_zero() || reason == "quota_exhausted";
        self.generation += 1;
        Err(info)
    }

    fn cooldown(&mut self, ticket: &Ticket, now: Instant, remaining: Duration) -> Result<Duration> {
        let cooldown = self
            .deadline
            .map(|until| until.saturating_duration_since(now))
            .unwrap_or_default();
        if self.generation != ticket.generation
            || (self.suspended && (self.deadline.is_none() || !cooldown.is_zero()))
            || cooldown > remaining
        {
            let info = self.last_limit.clone().unwrap_or(RateLimit {
                reason: "rate_limited",
                status: "stopped",
                retry_at: None,
                retry_at_source: None,
            });
            return Err(HttpTransport::limit_error(RateLimit {
                status: if info.status == "retry_exhausted" {
                    info.status
                } else {
                    "stopped"
                },
                ..info
            }));
        }
        self.suspended = false;
        Ok(cooldown)
    }
}

static QUEUES: LazyLock<HashMap<Source, SourceQueue>> = LazyLock::new(|| {
    Source::ALL
        .into_iter()
        .map(|source| (source, SourceQueue::default()))
        .collect()
});

pub(crate) struct HttpTransport {
    client: Client,
    source: Source,
    identity: [u8; 32],
    policy: Policy,
}

impl HttpTransport {
    pub fn new(
        client: Client,
        source: Source,
        token: Option<&str>,
        user: Option<&str>,
        proxy: &str,
    ) -> Self {
        // NextMoe 的额度按账号隔离，缓存中只保存摘要。
        let mut identity = Sha256::new();
        if source == Source::Kun {
            match (token.filter(|token| !token.is_empty()), user) {
                (Some(_), Some(user)) => {
                    identity.update(b"user:");
                    identity.update(user);
                }
                (Some(token), None) => {
                    identity.update(b"credential:");
                    identity.update(token);
                }
                (None, _) => {
                    identity.update(b"anonymous:");
                    identity.update(proxy);
                }
            }
        }
        Self {
            client,
            source,
            identity: identity.finalize().into(),
            policy: Policy::for_source(source, token.is_some_and(|token| !token.is_empty())),
        }
    }

    async fn prepare(
        &self,
        request: &Request,
        remaining: Option<Duration>,
    ) -> Result<(Client, Duration)> {
        if self.source != Source::Bgm {
            return Ok((self.client.clone(), remaining.unwrap_or(ATTEMPT_BUDGET)));
        }
        let started = Instant::now();
        let (client, ech) = tokio::time::timeout(
            request.budget(true, remaining),
            crate::network::bangumi_client(&request.url),
        )
        .await
        .map_err(|_| Error::new("http_transport_failed", "Bangumi 连接超时"))?
        .map_err(|message| Error::new("http_transport_failed", message))?;
        let budget = request.budget(ech, remaining);
        Ok((client, budget.saturating_sub(started.elapsed())))
    }

    async fn send_once(
        client: &Client,
        request: &Request,
        timeout: Duration,
    ) -> Result<RawResponse> {
        let host = request.url.host_str().map(str::to_owned);
        let mut builder = client
            .request(request.method.clone(), request.url.clone())
            .timeout(timeout);
        for (key, value) in &request.headers {
            builder = builder.header(*key, value);
        }
        if let Some(body) = &request.body {
            builder = builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(body.to_string());
        }
        let error = |error: tauri_plugin_http::reqwest::Error| {
            let details = crate::network::format_error_chain(&error).to_lowercase();
            let transient =
                (error.is_timeout() || error.is_connect() || error.is_body() || error.is_request())
                    && !["cancel", "aborted", "certificate", "dns"]
                        .iter()
                        .any(|word| details.contains(word));
            // 代理、令牌和带鉴权参数的 URL 不能进入客户端错误。
            let mut failure = Error::new("http_transport_failed", error.without_url().to_string());
            failure.host = host.clone();
            failure.transient = transient;
            failure
        };
        let reply = builder.send().await.map_err(error)?;
        let status = reply.status();
        let headers = reply.headers().clone();
        let text = reply.text().await.map_err(error)?;
        Ok(RawResponse {
            status,
            headers,
            text,
            host,
        })
    }

    fn limit_error(info: RateLimit) -> Error {
        let mut error = Error::new("metadata_rate_limited", "来源请求已被限流");
        error.rate_limit = Some(Box::new(info));
        error.status = Some(429);
        error
    }
}

struct RawResponse {
    status: StatusCode,
    headers: header::HeaderMap,
    text: String,
    host: Option<String>,
}

impl RawResponse {
    fn into_result(self) -> Result<String> {
        if self.status.is_success() {
            return Ok(self.text);
        }
        let mut error = Error::new(
            "http_response_error",
            format!("来源请求返回 HTTP {}", self.status),
        );
        error.status = Some(self.status.as_u16());
        error.host = self.host;
        error.body = serde_json::from_str(&self.text).ok();
        Err(error)
    }

    fn limit_reason(&self, source: Source) -> Option<&'static str> {
        let status = self.status.as_u16();
        if status != 429 && !(status == 200 && source == Source::Ymgal) {
            return None;
        }
        let code: Value = serde_json::from_str::<Value>(&self.text)
            .ok()
            .and_then(|body| body.get("code").cloned())
            .unwrap_or_default();
        match (source, status, code.as_str()) {
            (Source::Kun, 429, Some("QUOTA_EXCEEDED")) => Some("quota_exhausted"),
            (_, 429, _) => Some("rate_limited"),
            (Source::Ymgal, 200, _) if code == 429 || code == "429" => Some("rate_limited"),
            _ => None,
        }
    }

    fn server_cooldown(&self, source: Source, reason: &str) -> Option<(Duration, &'static str)> {
        let read = |name| self.headers.get(name).and_then(|value| value.to_str().ok());
        let retry_after = read("retry-after").and_then(|value| {
            parse_seconds(value).or_else(|| {
                let retry = httpdate::parse_http_date(value).ok()?;
                Some(retry.duration_since(SystemTime::now()).unwrap_or_default())
            })
        });
        if let Some(wait) = retry_after {
            return Some((wait, "retry_after"));
        }
        if reason == "quota_exhausted" || !matches!(source, Source::Kun | Source::Hikarinagi) {
            return None;
        }
        let reset = read("x-ratelimit-reset")
            .and_then(parse_seconds)
            .or_else(|| {
                (source == Source::Kun)
                    .then(|| read("ratelimit"))
                    .flatten()?
                    .split(',')
                    .filter_map(|part| part.split_once('='))
                    .find_map(|(key, value)| {
                        key.trim()
                            .eq_ignore_ascii_case("reset")
                            .then(|| parse_seconds(value))
                            .flatten()
                    })
            });
        reset.map(|wait| (wait, "rate_limit_reset"))
    }
}

fn parse_seconds(value: &str) -> Option<Duration> {
    Duration::try_from_secs_f64(value.trim().parse::<f64>().ok()?).ok()
}

#[async_trait]
impl Transport for HttpTransport {
    async fn send(&self, request: Request) -> Result<String> {
        if !request.rate_limited {
            let (client, timeout) = self.prepare(&request, None).await?;
            return Self::send_once(&client, &request, timeout)
                .await?
                .into_result();
        }
        let queue = &QUEUES[&self.source];
        let ticket = queue
            .state
            .lock()
            .quotas
            .entry(self.identity)
            .or_default()
            .ticket();
        let mut retries = 0;
        let mut retry_budget = None;
        let mut auto_wait = AUTO_WAIT_BUDGET;
        loop {
            let serial = queue.serial.lock().await;
            let now = Instant::now();
            let (wait, cooldown) = {
                let mut state = queue.state.lock();
                let cooldown = state
                    .quotas
                    .entry(self.identity)
                    .or_default()
                    .cooldown(&ticket, now, auto_wait)?;
                let delay = state
                    .next_start
                    .map(|time| time.saturating_duration_since(now))
                    .unwrap_or_default();
                let wait = delay.max(cooldown);
                if wait.is_zero() {
                    state.next_start = Some(now + self.policy.interval);
                }
                (wait, cooldown)
            };
            if !wait.is_zero() {
                drop(serial);
                tokio::time::sleep(wait).await;
                auto_wait = auto_wait.saturating_sub(cooldown);
                continue;
            }
            // 来源限速与响应分类共享串行队列，账号冷却期间释放队列。
            let (client, timeout) = self.prepare(&request, retry_budget).await?;
            let started = Instant::now();
            let response = Self::send_once(&client, &request, timeout).await;
            if let Ok(reply) = &response {
                let mut state = queue.state.lock();
                let quota = state.quotas.entry(self.identity).or_default();
                if let Some(reason) = reply.limit_reason(self.source) {
                    let server_wait = reply.server_cooldown(self.source, reason);
                    quota
                        .record_limit(self.policy, reason, server_wait, retries, auto_wait)
                        .map_err(Self::limit_error)?;
                    retries += 1;
                    continue;
                }
                if reply.status.is_success() {
                    quota.consecutive = 0;
                    quota.last_limit = None;
                }
            }
            drop(serial);
            let error = match response {
                Ok(reply) => reply.into_result(),
                Err(error) => Err(error),
            };
            if request.retry_transient
                && retry_budget.is_none()
                && error.as_ref().is_err_and(|error| {
                    matches!(error.status, Some(408 | 500 | 502 | 503 | 504)) || error.transient
                })
            {
                let delay = Duration::from_millis(500);
                let remaining = timeout.saturating_sub(started.elapsed() + delay);
                if !remaining.is_zero() {
                    retry_budget = Some(remaining);
                    tokio::time::sleep(delay).await;
                    continue;
                }
            }
            return error;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_initial_ech_reads_get_the_longer_budget() {
        let search = Request::post("https://api.bgm.tv/v0/search/subjects", Value::Null).unwrap();
        assert_eq!(search.budget(false, None), ATTEMPT_BUDGET);
        assert_eq!(search.budget(true, None), crate::network::ECH_READ_TIMEOUT);
        let remaining = Duration::from_secs(3);
        assert_eq!(search.budget(true, Some(remaining)), remaining);
        assert_eq!(search.budget(false, Some(remaining)), remaining);
        assert_eq!(search.clone().mutation().budget(true, None), ATTEMPT_BUDGET);
        assert_eq!(search.unmetered().budget(true, None), ATTEMPT_BUDGET);
    }

    #[test]
    fn a_quota_without_reset_blocks_old_waiters_and_allows_a_new_probe() {
        let mut quota = Quota::default();
        let first = quota.ticket();
        let waiting = quota.ticket();
        let policy = Policy::for_source(Source::Kun, true);
        let result = quota.record_limit(policy, "quota_exhausted", None, 0, AUTO_WAIT_BUDGET);
        assert!(result.is_err_and(|info| info.retry_at.is_none()));
        assert!(
            quota
                .cooldown(&waiting, Instant::now(), AUTO_WAIT_BUDGET)
                .is_err()
        );
        let early = quota.ticket();
        assert!(
            quota
                .cooldown(&early, Instant::now(), AUTO_WAIT_BUDGET)
                .is_err()
        );
        drop((early, first, waiting));
        let probe = quota.ticket();
        assert_eq!(
            quota
                .cooldown(&probe, Instant::now(), AUTO_WAIT_BUDGET)
                .unwrap(),
            Duration::ZERO
        );
    }
}
