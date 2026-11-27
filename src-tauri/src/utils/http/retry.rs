use std::time::{Duration, Instant};
use tauri_plugin_http::reqwest::{Error, RequestBuilder, Response};

const REQUEST_BUDGET: Duration = Duration::from_secs(15);
const RETRY_DELAY: Duration = Duration::from_millis(500);

// 与前端公共 HTTP 保持相同预算；凭据请求只有建连阶段失败才能安全重放。
pub async fn send_with_connect_retry(
    request: impl Fn() -> RequestBuilder,
) -> Result<Response, Error> {
    let started = Instant::now();
    let mut retried = false;
    loop {
        match request()
            .timeout(REQUEST_BUDGET.saturating_sub(started.elapsed()))
            .send()
            .await
        {
            Ok(response) => return Ok(response),
            Err(error) => {
                let cause = super::format_error_chain(&error).to_lowercase();
                if retried
                    || !error.is_connect()
                    || cause.contains("certificate")
                    || cause.contains("dns")
                    || started.elapsed() + RETRY_DELAY >= REQUEST_BUDGET
                {
                    return Err(error);
                }
                retried = true;
                log::warn!(
                    "HTTP 建连失败，准备重试 attempt=1 delay_ms={}",
                    RETRY_DELAY.as_millis()
                );
                tokio::time::sleep(RETRY_DELAY).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::send_with_connect_retry;
    use std::cell::Cell;
    use tauri_plugin_http::reqwest::Client;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn token_endpoint(status: Option<u16>) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            let mut buffer = [0; 1024];
            while !received.ends_with(b"code=one-use") {
                let length = stream.read(&mut buffer).await.unwrap();
                assert!(length > 0, "请求体未完整送达");
                received.extend_from_slice(&buffer[..length]);
            }
            if let Some(status) = status {
                stream.write_all(format!(
                    "HTTP/1.1 {status} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                ).as_bytes()).await.unwrap();
            }
        });
        (url, server)
    }

    #[tokio::test]
    async fn retries_connection_failures_but_stops_after_two_attempts() {
        let reserved = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let unavailable = format!("http://{}/token", reserved.local_addr().unwrap());
        drop(reserved);
        let client = Client::builder().no_proxy().build().unwrap();
        let attempts = Cell::new(0);
        let (url, server) = token_endpoint(Some(200)).await;
        let response = send_with_connect_retry(|| {
            attempts.set(attempts.get() + 1);
            let target = if attempts.get() == 1 {
                &unavailable
            } else {
                &url
            };
            client.post(target).body("code=one-use")
        })
        .await
        .unwrap();
        assert!(response.status().is_success());
        assert_eq!(attempts.get(), 2);
        server.await.unwrap();

        attempts.set(0);
        let _error = send_with_connect_retry(|| {
            attempts.set(attempts.get() + 1);
            client.post(&unavailable).body("code=one-use")
        })
        .await
        .unwrap_err();
        assert_eq!(attempts.get(), 2);
    }

    #[tokio::test]
    async fn never_replays_a_request_after_it_reaches_the_server() {
        let client = Client::builder().no_proxy().build().unwrap();
        // HTTP 错误与已发送后的断连都不能重放一次性凭据。
        for status in [Some(503), None] {
            let (url, server) = token_endpoint(status).await;
            let attempts = Cell::new(0);
            let result = send_with_connect_retry(|| {
                attempts.set(attempts.get() + 1);
                client.post(&url).body("code=one-use")
            })
            .await;
            assert_eq!(attempts.get(), 1);
            match status {
                Some(code) => assert_eq!(result.unwrap().status().as_u16(), code),
                None => assert!(result.is_err()),
            }
            server.await.unwrap();
        }
    }
    #[tokio::test]
    async fn tls_connect_timeouts_share_one_request_budget() {
        use std::time::{Duration, Instant};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("https://{}/token", listener.local_addr().unwrap());
        // 接受 TCP 但不回应 TLS，模拟握手阶段的暂时无响应。
        let server = tokio::spawn(async move {
            let mut streams = Vec::new();
            loop {
                streams.push(listener.accept().await.unwrap().0);
            }
        });
        let client = Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let attempts = Cell::new(0);
        let started = Instant::now();
        let error = send_with_connect_retry(|| {
            attempts.set(attempts.get() + 1);
            client.post(&url).body("code=one-use")
        })
        .await
        .unwrap_err();
        server.abort();
        assert!(error.is_timeout());
        assert_eq!(attempts.get(), 2);
        assert!(
            started.elapsed() < Duration::from_secs(17),
            "重试不能重新获得完整超时预算"
        );
    }
}
