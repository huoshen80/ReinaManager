//! Hikarinagi OIDC OAuth 授权模块。
//!
//! Hikarinagi 使用授权码 + PKCE；客户端不保存 client secret，refresh token 仅写入本地用户设置。

use std::time::{Duration, Instant};

use chrono::Utc;
use sea_orm::DatabaseConnection;
use serde::Deserialize;
use tauri::AppHandle;

use super::session;
use crate::entity::user::HikarinagiAuth;
use crate::entity::user::OAuthProvider;
use crate::oauth::shared::{
    cancel_oauth_callback, format_oauth_transport_error, generate_oauth_state, generate_pkce_pair,
    oauth_error_code, start_oauth_callback,
};
use crate::utils::http::{get_client, has_effective_proxy, send_with_connect_retry};

const HIKARINAGI_CLIENT_ID: &str = "hkn_hVbw2qChqzo2avRl";
const HIKARINAGI_REDIRECT_URI: &str = "http://127.0.0.1:23380/callback/hikarinagi";
const HIKARINAGI_CALLBACK_PORT: u16 = 23380;
const HIKARINAGI_CALLBACK_PATH: &str = "/callback/hikarinagi";
const HIKARINAGI_CALLBACK_TIMEOUT: Duration = Duration::from_secs(300);
const HIKARINAGI_AUTHORIZATION_ENDPOINT: &str = "https://id.hikarinagi.org/oidc/auth";
const HIKARINAGI_TOKEN_ENDPOINT: &str = "https://id.hikarinagi.org/oidc/token";
// 新增权限后旧授权需重新登录，不能由刷新隐式提权。
const HIKARINAGI_SCOPES: &str =
    "openid user:read catalog:full catalog:sync status:read status:write offline_access";

#[derive(Debug, Deserialize)]
struct HikarinagiTokenResponse {
    access_token: String,
    expires_in: i64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

pub(super) async fn start_login(app: AppHandle) -> Result<String, String> {
    session::begin_login(OAuthProvider::Hikarinagi);
    let state = generate_oauth_state()?;
    let nonce = generate_oauth_state()?;
    let (code_verifier, code_challenge) = generate_pkce_pair()?;

    start_oauth_callback(
        app,
        "hikarinagi",
        HIKARINAGI_CALLBACK_PORT,
        HIKARINAGI_CALLBACK_PATH,
        HIKARINAGI_CALLBACK_TIMEOUT,
        state.clone(),
        Some(code_verifier),
    )?;

    let mut url = url::Url::parse(HIKARINAGI_AUTHORIZATION_ENDPOINT)
        .map_err(|error| format!("构造 Hikarinagi 授权地址失败: {error}"))?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", HIKARINAGI_CLIENT_ID)
        .append_pair("redirect_uri", HIKARINAGI_REDIRECT_URI)
        .append_pair("scope", HIKARINAGI_SCOPES)
        .append_pair("prompt", "consent")
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &code_challenge)
        .append_pair("code_challenge_method", "S256");

    Ok(url.to_string())
}

pub(super) async fn exchange_code(
    db: &DatabaseConnection,
    code: String,
    code_verifier: String,
) -> Result<session::Snapshot, String> {
    let ticket = session::login_ticket(OAuthProvider::Hikarinagi).await;
    let token_response = request_token(&[
        ("grant_type", "authorization_code"),
        ("client_id", HIKARINAGI_CLIENT_ID),
        ("code", code.trim()),
        ("redirect_uri", HIKARINAGI_REDIRECT_URI),
        ("code_verifier", code_verifier.trim()),
    ])
    .await?;

    let auth = HikarinagiAuth {
        access_token: token_response.access_token,
        refresh_token: token_response.refresh_token,
        expires_at: Some(Utc::now().timestamp() + token_response.expires_in),
        user_id: None,
        name: None,
        // OAuth 允许在授权范围与请求一致时省略 scope，此时保存本次明确请求的范围。
        scope: token_response
            .scope
            .or_else(|| Some(HIKARINAGI_SCOPES.to_string())),
    };

    let snapshot = session::replace_auth(
        db,
        OAuthProvider::Hikarinagi,
        Some(ticket),
        Some(serde_json::to_value(&auth).map_err(|_| session::STORE_ERROR.to_string())?),
    )
    .await?;
    log::info!(
        "Hikarinagi OAuth 授权信息已保存 expires_at={:?}",
        auth.expires_at
    );
    Ok(snapshot)
}

pub(super) async fn cancel_login() -> Result<(), String> {
    session::begin_login(OAuthProvider::Hikarinagi);
    cancel_oauth_callback(HIKARINAGI_CALLBACK_PORT, HIKARINAGI_CALLBACK_PATH)
}

pub(super) async fn refresh_credentials(
    auth: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let token = request_token(&[
        ("grant_type", "refresh_token"),
        ("client_id", HIKARINAGI_CLIENT_ID),
        (
            "refresh_token",
            auth["refresh_token"].as_str().unwrap_or_default(),
        ),
    ])
    .await?;
    let mut patch = serde_json::json!({"access_token":token.access_token,"expires_at":Utc::now().timestamp().saturating_add(token.expires_in)});
    if let Some(refresh) = token.refresh_token {
        patch["refresh_token"] = refresh.into();
    }
    if let Some(scope) = token.scope {
        patch["scope"] = scope.into();
    }
    Ok(patch)
}

async fn request_token(params: &[(&str, &str)]) -> Result<HikarinagiTokenResponse, String> {
    let started = Instant::now();
    let grant_type = params
        .iter()
        .find_map(|(key, value)| (*key == "grant_type").then_some(*value))
        .unwrap_or("unknown");
    let proxy = has_effective_proxy();
    log::debug!(
        "Hikarinagi OAuth token 请求开始 grant_type={grant_type} endpoint={HIKARINAGI_TOKEN_ENDPOINT} proxy={proxy}"
    );
    let mut status = None;
    let result = async {
        let response =
            send_with_connect_retry(|| get_client().post(HIKARINAGI_TOKEN_ENDPOINT).form(params))
                .await
                .map_err(|error| {
                    format!(
                        "请求 Hikarinagi OAuth 接口失败: {}",
                        format_oauth_transport_error(error)
                    )
                })?;
        let response_status = response.status();
        status = Some(response_status);
        let text = response.text().await.map_err(|error| {
            format!(
                "读取 Hikarinagi OAuth 响应失败 (HTTP {response_status}): {}",
                format_oauth_transport_error(error)
            )
        })?;
        parse_token_response(response_status, &text)
    }
    .await;
    match &result {
        Ok(_) => log::debug!(
            "Hikarinagi OAuth token 请求成功 grant_type={grant_type} status={status:?} elapsed_ms={}",
            started.elapsed().as_millis()
        ),
        Err(error) => log::warn!(
            "Hikarinagi OAuth token 请求失败 grant_type={grant_type} status={status:?} elapsed_ms={} proxy={proxy} error={error}",
            started.elapsed().as_millis()
        ),
    }
    result
}

fn parse_token_response(
    status: tauri_plugin_http::reqwest::StatusCode,
    text: &str,
) -> Result<HikarinagiTokenResponse, String> {
    if !status.is_success() {
        let code = oauth_error_code(text);
        let error = format!("Hikarinagi OAuth 请求失败 (HTTP {status}): {code}");
        return Err(
            if matches!(status.as_u16(), 400 | 401) && code == "invalid_grant" {
                format!("oauth_auth_expired: {error}")
            } else {
                error
            },
        );
    }
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|_| "解析 Hikarinagi OAuth 响应失败: 响应不是有效 JSON".to_string())?;
    let token_value = value.get("data").cloned().unwrap_or(value);
    let token_response: HikarinagiTokenResponse = serde_json::from_value(token_value)
        .map_err(|_| "解析 Hikarinagi OAuth token 失败: 响应字段不完整或类型错误".to_string())?;
    if token_response.access_token.trim().is_empty() {
        return Err("Hikarinagi OAuth 响应缺少 access_token".to_string());
    }

    Ok(token_response)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    user_id: i64,
    name: String,
}

pub(super) async fn update_profile(
    db: &DatabaseConnection,
    access_token: String,
    profile: Profile,
) -> Result<Option<session::Snapshot>, String> {
    let Profile { user_id, name } = profile;
    if user_id <= 0 || name.trim().is_empty() {
        return Err("Hikarinagi 用户资料无效".into());
    }
    session::update_profile(
        db,
        OAuthProvider::Hikarinagi,
        &access_token,
        serde_json::json!({"user_id":user_id,"name":name}),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_plugin_http::reqwest::StatusCode;

    #[test]
    fn parses_standard_and_wrapped_token_responses() {
        let token = serde_json::json!({"access_token": "secret", "expires_in": 3600});
        for value in [token.clone(), serde_json::json!({"data": token})] {
            let response = parse_token_response(StatusCode::OK, &value.to_string()).unwrap();
            assert_eq!(response.access_token, "secret");
        }
    }

    #[test]
    fn errors_never_include_token_response_contents() {
        for body in [
            r#"{"access_token":"secret","refresh_token":"private","expires_in":"secret"}"#,
            r#"{"access_token":"secret""#,
        ] {
            let error = parse_token_response(StatusCode::OK, body).unwrap_err();
            assert!(!error.contains("secret") && !error.contains("private"));
        }
        assert!(
            parse_token_response(StatusCode::OK, r#"{"access_token":" ","expires_in":3600}"#)
                .is_err()
        );
        for code in ["invalid_grant", "secret"] {
            let body = serde_json::json!({"error": code, "error_description": "private", "access_token": "secret"});
            let error =
                parse_token_response(StatusCode::BAD_REQUEST, &body.to_string()).unwrap_err();
            assert!(!error.contains("secret") && !error.contains("private"));
            assert!(error.contains(if code == "invalid_grant" {
                "invalid_grant"
            } else {
                "unknown_error"
            }));
        }
    }
}
