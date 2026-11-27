//! NextMoe public client 授权，与其它账号统一保存到用户数据库。

use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use chrono::Utc;
use sea_orm::DatabaseConnection;
use serde::Deserialize;
use tauri::AppHandle;
use tokio::sync::Mutex;

use super::session;
use super::shared::{
    cancel_oauth_callback, format_oauth_transport_error, generate_oauth_state, generate_pkce_pair,
    oauth_error_code, start_oauth_callback,
};
use crate::entity::user::NextmoeAuth;
use crate::entity::user::OAuthProvider;
use crate::utils::http::{get_client, has_effective_proxy, send_with_connect_retry};

const CLIENT_ID: &str = "741bebbd822505a5e13c13e711fb8801";
const REDIRECT_URI: &str = "http://127.0.0.1:23380/callback/nextmoe";
const CALLBACK_PORT: u16 = 23380;
const CALLBACK_PATH: &str = "/callback/nextmoe";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const AUTHORIZATION_ENDPOINT: &str = "https://account.nextmoe.com/api/v1/oauth/authorize";
const TOKEN_ENDPOINT: &str = "https://account.nextmoe.com/api/v1/oauth/token";
const SCOPES: &str = "openid profile catalog:read folder:read";
const AUTH_EXPIRED: &str = "oauth_auth_expired: Kungal 授权已失效，请重新登录";
const LOGIN_CANCELLED: &str = "Kungal 登录已取消或过期，请重新登录";

#[derive(Clone, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
    scope: Option<String>,
    token_type: Option<String>,
}

#[derive(Deserialize)]
pub struct Profile {
    sub: String,
    name: Option<String>,
    picture: Option<String>,
}

struct PendingLogin {
    verifier: String,
    deadline: Instant,
    generation: u64,
}

#[derive(Default)]
struct LoginState {
    login: Option<PendingLogin>,
}

static LOGIN_STATE: OnceLock<Mutex<LoginState>> = OnceLock::new();
static LOGIN_GENERATION: AtomicU64 = AtomicU64::new(0);

fn login_state() -> &'static Mutex<LoginState> {
    LOGIN_STATE.get_or_init(|| Mutex::new(LoginState::default()))
}

fn login_is_current(generation: u64) -> bool {
    LOGIN_GENERATION.load(Ordering::SeqCst) == generation
}

fn auth_from_response(response: TokenResponse) -> NextmoeAuth {
    NextmoeAuth {
        access_token: response.access_token,
        refresh_token: Some(response.refresh_token),
        expires_at: Utc::now().timestamp().saturating_add(response.expires_in),
        scope: response.scope.unwrap_or_else(|| SCOPES.to_string()),
        ..Default::default()
    }
}

pub(super) fn validate_scope(auth: &serde_json::Value) -> Result<(), String> {
    let auth: NextmoeAuth =
        serde_json::from_value(auth.clone()).map_err(|_| session::STORE_ERROR.to_string())?;
    require_catalog_scope(&auth)
}

fn require_catalog_scope(auth: &NextmoeAuth) -> Result<(), String> {
    if !auth
        .scope
        .split_whitespace()
        .any(|scope| scope == "catalog:read")
    {
        return Err("nextmoe_scope_required: Kungal 授权缺少 catalog:read，请重新登录".to_string());
    }
    Ok(())
}

pub(super) async fn start_login(app: AppHandle) -> Result<String, String> {
    session::begin_login(OAuthProvider::Nextmoe);
    let generation = LOGIN_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let state = generate_oauth_state()?;
    let (verifier, challenge) = generate_pkce_pair()?;
    let mut url = url::Url::parse(AUTHORIZATION_ENDPOINT)
        .map_err(|_| "构造 Kungal 授权地址失败".to_string())?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", CLIENT_ID)
        .append_pair("redirect_uri", REDIRECT_URI)
        .append_pair("scope", SCOPES)
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    let mut session = login_state().lock().await;
    if !login_is_current(generation) {
        return Err(LOGIN_CANCELLED.to_string());
    }
    cancel_oauth_callback(CALLBACK_PORT, CALLBACK_PATH)?;
    start_oauth_callback(
        app,
        "nextmoe",
        CALLBACK_PORT,
        CALLBACK_PATH,
        LOGIN_TIMEOUT,
        state,
        Some(verifier.clone()),
    )?;
    session.login = Some(PendingLogin {
        verifier,
        deadline: Instant::now() + LOGIN_TIMEOUT,
        generation,
    });
    Ok(url.to_string())
}

pub(super) async fn cancel_login() -> Result<(), String> {
    session::begin_login(OAuthProvider::Nextmoe);
    // 先失效代次，取消不能被在途网络请求持有的锁推迟。
    LOGIN_GENERATION.fetch_add(1, Ordering::SeqCst);
    cancel_oauth_callback(CALLBACK_PORT, CALLBACK_PATH)?;
    login_state().lock().await.login = None;
    Ok(())
}

pub(super) async fn exchange_code(
    db: &DatabaseConnection,
    code: String,
    code_verifier: String,
) -> Result<session::Snapshot, String> {
    let login = login_state()
        .lock()
        .await
        .login
        .take()
        .ok_or_else(|| LOGIN_CANCELLED.to_string())?;
    if login.deadline <= Instant::now()
        || login.verifier != code_verifier
        || code.trim().is_empty()
        || !login_is_current(login.generation)
    {
        return Err(LOGIN_CANCELLED.to_string());
    }
    let ticket = session::login_ticket(OAuthProvider::Nextmoe).await;
    let response = request_token(
        &[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT_ID),
            ("code", code.trim()),
            ("redirect_uri", REDIRECT_URI),
            ("code_verifier", &code_verifier),
        ],
        false,
    )
    .await?;
    if !login_is_current(login.generation) {
        return Err(LOGIN_CANCELLED.to_string());
    }
    let auth = auth_from_response(response);
    require_catalog_scope(&auth)?;
    let snapshot = session::replace_auth(
        db,
        OAuthProvider::Nextmoe,
        Some(ticket),
        Some(serde_json::to_value(&auth).map_err(|_| session::STORE_ERROR.to_string())?),
    )
    .await?;
    log::info!("Kungal OAuth 授权信息已保存 expires_at={}", auth.expires_at);
    Ok(snapshot)
}

pub(super) async fn refresh_credentials(
    auth: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let token = request_token(
        &[
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT_ID),
            (
                "refresh_token",
                auth["refresh_token"].as_str().unwrap_or_default(),
            ),
        ],
        true,
    )
    .await?;
    let mut patch = serde_json::json!({"access_token":token.access_token,"refresh_token":token.refresh_token,"expires_at":Utc::now().timestamp().saturating_add(token.expires_in)});
    if let Some(scope) = token.scope {
        patch["scope"] = scope.into();
    }
    Ok(patch)
}

async fn request_token(params: &[(&str, &str)], is_refresh: bool) -> Result<TokenResponse, String> {
    let started = Instant::now();
    let grant_type = if is_refresh {
        "refresh_token"
    } else {
        "authorization_code"
    };
    let proxy = has_effective_proxy();
    log::debug!(
        "Kungal OAuth token 请求开始 grant_type={grant_type} endpoint={TOKEN_ENDPOINT} proxy={proxy}"
    );
    let mut status = None;
    let result = async {
        let response = send_with_connect_retry(|| get_client().post(TOKEN_ENDPOINT).form(params))
            .await
            .map_err(|error| {
                format!(
                    "请求 Kungal OAuth 接口失败: {}",
                    format_oauth_transport_error(error)
                )
            })?;
        let response_status = response.status();
        status = Some(response_status);
        let text = response.text().await.map_err(|error| {
            format!(
                "读取 Kungal OAuth 响应失败 (HTTP {response_status}): {}",
                format_oauth_transport_error(error)
            )
        })?;
        parse_token_response(response_status, &text, is_refresh)
    }
    .await;
    match &result {
        Ok(_) => log::debug!(
            "Kungal OAuth token 请求成功 grant_type={grant_type} status={status:?} elapsed_ms={}",
            started.elapsed().as_millis()
        ),
        Err(error) => log::warn!(
            "Kungal OAuth token 请求失败 grant_type={grant_type} status={status:?} elapsed_ms={} proxy={proxy} error={error}",
            started.elapsed().as_millis()
        ),
    }
    result
}

fn parse_token_response(
    status: tauri_plugin_http::reqwest::StatusCode,
    text: &str,
    is_refresh: bool,
) -> Result<TokenResponse, String> {
    if !status.is_success() {
        let code = oauth_error_code(text);
        if is_refresh && matches!(status.as_u16(), 400 | 401) && code == "invalid_grant" {
            return Err(AUTH_EXPIRED.to_string());
        }
        return Err(format!("Kungal OAuth 请求失败 (HTTP {status}): {code}"));
    }
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|_| "解析 Kungal OAuth 响应失败: 响应不是有效 JSON".to_string())?;
    let token: TokenResponse = serde_json::from_value(value)
        .map_err(|_| "解析 Kungal OAuth token 失败: 响应字段不完整或类型错误".to_string())?;
    if token.access_token.trim().is_empty()
        || token.refresh_token.trim().is_empty()
        || token.expires_in <= 0
        || token
            .token_type
            .as_deref()
            .is_some_and(|kind| !kind.eq_ignore_ascii_case("bearer"))
    {
        return Err(
            "Kungal OAuth 授权响应不完整: token 为空、有效期无效或 token_type 不受支持，请重新登录"
                .to_string(),
        );
    }
    Ok(token)
}

pub(super) async fn update_profile(
    db: &DatabaseConnection,
    access_token: String,
    info: Profile,
) -> Result<Option<session::Snapshot>, String> {
    let user_id = info.sub;
    if user_id.trim().is_empty() {
        return Err("Kungal 用户资料无效".into());
    }
    let mut patch = serde_json::json!({"user_id":user_id});
    if let Some(name) = info.name {
        patch["name"] = name.into();
    }
    if let Some(picture) = info.picture {
        patch["avatar"] = picture.into();
    }
    session::update_profile(db, OAuthProvider::Nextmoe, &access_token, patch).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rejected_refresh_credentials_expire_the_session() {
        use tauri_plugin_http::reqwest::StatusCode;

        let body = r#"{"error":"invalid_grant"}"#;
        for status in [StatusCode::BAD_REQUEST, StatusCode::UNAUTHORIZED] {
            assert_eq!(
                parse_token_response(status, body, true).err().unwrap(),
                AUTH_EXPIRED
            );
        }
        for (status, body, refresh) in [
            (StatusCode::BAD_REQUEST, body, false),
            (StatusCode::INTERNAL_SERVER_ERROR, body, true),
            (
                StatusCode::BAD_REQUEST,
                r#"{"error":"temporarily_unavailable"}"#,
                true,
            ),
        ] {
            let error = parse_token_response(status, body, refresh).err().unwrap();
            assert_ne!(error, AUTH_EXPIRED);
            assert!(error.contains(&status.as_u16().to_string()));
        }
    }

    #[test]
    fn response_errors_never_expose_credentials() {
        use tauri_plugin_http::reqwest::StatusCode;

        for body in [
            r#"{"error":"private-error","error_description":"private-description","access_token":"private-token"}"#,
            r#"{"access_token":"private-token","refresh_token":"private-refresh","expires_in":"private-expiry"}"#,
            r#"{"access_token":"private-token""#,
        ] {
            for status in [StatusCode::OK, StatusCode::BAD_REQUEST] {
                let error = parse_token_response(status, body, false).err().unwrap();
                assert!(!error.contains("private-"));
            }
        }
    }

    #[test]
    fn scope_validation_does_not_accept_partial_names() {
        let auth = NextmoeAuth {
            scope: "openid catalog:read-extra".into(),
            ..Default::default()
        };
        assert!(require_catalog_scope(&auth).is_err());
    }

    #[test]
    fn folder_read_is_requested_but_legacy_catalog_auth_remains_valid() {
        let scopes: Vec<_> = SCOPES.split_whitespace().collect();
        assert!(scopes.contains(&"folder:read"));
        assert!(!scopes.contains(&"folder:write"));
        let auth = NextmoeAuth {
            scope: "openid profile catalog:read".into(),
            ..Default::default()
        };
        assert!(require_catalog_scope(&auth).is_ok());
    }
}
