//! BGM OAuth 授权模块。
//!
//! 处理授权协议、Token 校验与资料字段校验。

use std::time::{Duration, Instant};

use chrono::Utc;
use sea_orm::DatabaseConnection;
use serde::Deserialize;
use tauri::AppHandle;

use super::session;
use crate::entity::user::BgmAuth;
use crate::entity::user::OAuthProvider;
use crate::network::{bangumi_client, send_with_connect_retry};
use crate::oauth::shared::{
    cancel_oauth_callback, format_oauth_transport_error, generate_oauth_state, oauth_error_code,
    start_oauth_callback,
};

const BGM_APP_ID: &str = "bgm606669f8b19c14e6e";
const BGM_REDIRECT_URI: &str = "http://127.0.0.1:23380/callback";
const BGM_CALLBACK_PORT: u16 = 23380;
const BGM_CALLBACK_PATH: &str = "/callback";
const BGM_CALLBACK_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Deserialize)]
struct BgmTokenResponse {
    access_token: String,
    expires_in: i64,
    refresh_token: Option<String>,
}

pub(super) async fn start_login(app: AppHandle) -> Result<String, String> {
    session::begin_login(OAuthProvider::Bgm);
    let state = generate_oauth_state()?;

    start_oauth_callback(
        app,
        "bgm",
        BGM_CALLBACK_PORT,
        BGM_CALLBACK_PATH,
        BGM_CALLBACK_TIMEOUT,
        state.clone(),
        None,
    )?;

    let mut url = url::Url::parse("https://bgm.tv/oauth/authorize")
        .map_err(|e| format!("构造 BGM 授权地址失败: {}", e))?;
    url.query_pairs_mut()
        .append_pair("client_id", BGM_APP_ID)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", BGM_REDIRECT_URI)
        .append_pair("state", &state);

    Ok(url.to_string())
}

pub(super) async fn cancel_login() -> Result<(), String> {
    session::begin_login(OAuthProvider::Bgm);
    cancel_oauth_callback(BGM_CALLBACK_PORT, BGM_CALLBACK_PATH)
}

pub(super) async fn login_token(
    db: &DatabaseConnection,
    access_token: String,
) -> Result<session::Snapshot, String> {
    let access_token = access_token.trim().to_string();
    if access_token.is_empty() {
        return Err("BGM Token 不能为空".into());
    }
    session::begin_login(OAuthProvider::Bgm);
    let ticket = session::login_ticket(OAuthProvider::Bgm).await;
    let url = url::Url::parse("https://bgm.tv/oauth/token_status").unwrap();
    let (client, _) = bangumi_client(&url).await?;
    let response = send_with_connect_retry(|| {
        client
            .post(url.clone())
            .bearer_auth(&access_token)
            .header("Content-Type", "application/json")
            .body("null")
    })
    .await
    .map_err(|error| {
        format!(
            "查询 BGM Token 状态失败: {}",
            format_oauth_transport_error(error)
        )
    })?;
    let status = response.status();
    let text = response.text().await.map_err(|error| {
        format!(
            "读取 BGM Token 状态失败: {}",
            format_oauth_transport_error(error)
        )
    })?;
    if !status.is_success() {
        return Err(format!("查询 BGM Token 状态失败 (HTTP {status})"));
    }
    #[derive(Deserialize)]
    struct TokenStatus {
        expires: Option<i64>,
    }
    let status: TokenStatus =
        serde_json::from_str(&text).map_err(|_| "BGM Token 状态响应格式无效".to_string())?;
    let auth = BgmAuth {
        access_token,
        expires_at: status.expires,
        ..Default::default()
    };
    session::replace_auth(
        db,
        OAuthProvider::Bgm,
        Some(ticket),
        Some(serde_json::to_value(auth).map_err(|_| session::STORE_ERROR.to_string())?),
    )
    .await
}

pub(super) async fn exchange_code(
    db: &DatabaseConnection,
    code: String,
) -> Result<session::Snapshot, String> {
    let ticket = session::login_ticket(OAuthProvider::Bgm).await;
    let app_secret = read_bgm_app_secret()?;

    let token_resp = request_token(&serde_json::json!({
        "grant_type": "authorization_code",
        "client_id": BGM_APP_ID,
        "client_secret": app_secret,
        "code": code,
        "redirect_uri": BGM_REDIRECT_URI,
    }))
    .await?;

    let auth = BgmAuth {
        access_token: token_resp.access_token,
        refresh_token: token_resp.refresh_token,
        expires_at: Some(Utc::now().timestamp() + token_resp.expires_in),
        username: None,
        nickname: None,
    };

    let snapshot = session::replace_auth(
        db,
        OAuthProvider::Bgm,
        Some(ticket),
        Some(serde_json::to_value(&auth).map_err(|_| session::STORE_ERROR.to_string())?),
    )
    .await?;
    log::info!("BGM OAuth 授权信息已保存 expires_at={:?}", auth.expires_at);
    Ok(snapshot)
}

pub(super) async fn refresh_credentials(
    auth: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let token = request_token(&serde_json::json!({
        "grant_type":"refresh_token", "client_id":BGM_APP_ID, "client_secret":read_bgm_app_secret()?,
        "refresh_token":auth["refresh_token"].as_str().unwrap_or_default(), "redirect_uri":BGM_REDIRECT_URI
    })).await?;
    let mut patch = serde_json::json!({"access_token":token.access_token,"expires_at":Utc::now().timestamp().saturating_add(token.expires_in)});
    if let Some(refresh) = token.refresh_token {
        patch["refresh_token"] = refresh.into();
    }
    Ok(patch)
}

fn read_bgm_app_secret() -> Result<String, String> {
    if let Some(value) = option_env!("BGM_APP_SECRET") {
        let value = value.trim().to_string();
        if !value.is_empty() {
            return Ok(value);
        }
    }

    std::env::var("BGM_APP_SECRET")
        .map(|value| value.trim().to_string())
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "缺少环境变量 BGM_APP_SECRET".to_string())
}

async fn request_token(body: &serde_json::Value) -> Result<BgmTokenResponse, String> {
    let started = Instant::now();
    let grant_type = body
        .get("grant_type")
        .and_then(|value| value.as_str())
        .unwrap_or("unknown");
    log::debug!(
        "BGM OAuth token 请求开始 grant_type={grant_type} endpoint=https://bgm.tv/oauth/access_token"
    );
    let mut status = None;
    let result = async {
        let body = serde_json::to_vec(body)
            .map_err(|error| format!("序列化 BGM OAuth 请求体失败: {error}"))?;
        let url = url::Url::parse("https://bgm.tv/oauth/access_token").unwrap();
        let (client, _) = bangumi_client(&url).await?;
        let response = send_with_connect_retry(|| {
            client
                .post(url.clone())
                .header("Content-Type", "application/json")
                .body(body.clone())
        })
        .await
        .map_err(|error| {
            format!(
                "请求 BGM OAuth 接口失败: {}",
                format_oauth_transport_error(error)
            )
        })?;
        let response_status = response.status();
        status = Some(response_status);
        let text = response.text().await.map_err(|error| {
            format!(
                "读取 BGM OAuth 响应失败 (HTTP {response_status}): {}",
                format_oauth_transport_error(error)
            )
        })?;
        parse_token_response(response_status, &text)
    }
    .await;
    match &result {
        Ok(_) => log::debug!(
            "BGM OAuth token 请求成功 grant_type={grant_type} status={status:?} elapsed_ms={}",
            started.elapsed().as_millis()
        ),
        Err(error) => log::warn!(
            "BGM OAuth token 请求失败 grant_type={grant_type} status={status:?} elapsed_ms={} error={error}",
            started.elapsed().as_millis()
        ),
    }
    result
}

fn parse_token_response(
    status: tauri_plugin_http::reqwest::StatusCode,
    text: &str,
) -> Result<BgmTokenResponse, String> {
    if !status.is_success() {
        let code = oauth_error_code(text);
        let error = format!("BGM OAuth 请求失败 (HTTP {status}): {code}");
        return Err(
            if matches!(status.as_u16(), 400 | 401) && code == "invalid_grant" {
                format!("oauth_auth_expired: {error}")
            } else {
                error
            },
        );
    }
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|_| "解析 BGM OAuth 响应失败: 响应不是有效 JSON".to_string())?;
    serde_json::from_value(value)
        .map_err(|_| "解析 BGM OAuth token 失败: 响应字段不完整或类型错误".to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    username: String,
    nickname: String,
    expires_at: Option<i64>,
}

pub(super) async fn update_profile(
    db: &DatabaseConnection,
    access_token: String,
    profile: Profile,
) -> Result<Option<session::Snapshot>, String> {
    let Profile {
        username,
        nickname,
        expires_at,
    } = profile;
    if username.trim().is_empty() {
        return Err("BGM 用户名不能为空".into());
    }
    let mut profile = serde_json::json!({"username": username, "nickname": nickname});
    if let Some(expires_at) = expires_at {
        if expires_at <= 0 {
            return Err("BGM 授权有效期无效".into());
        }
        profile["expires_at"] = expires_at.into();
    }
    session::update_profile(db, OAuthProvider::Bgm, &access_token, profile).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_plugin_http::reqwest::StatusCode;

    #[test]
    fn response_errors_hide_credentials_and_keep_refresh_failure_reason() {
        let body = r#"{"error":"invalid_grant","error_description":"private-description","access_token":"private-token"}"#;
        let error = parse_token_response(StatusCode::BAD_REQUEST, body).unwrap_err();
        assert!(error.contains("400") && error.contains("invalid_grant"));
        assert!(!error.contains("private-"));

        for body in [
            r#"{"error":"private-error","refresh_token":"private-token"}"#,
            r#"{"access_token":"private-token","expires_in":"private-expiry"}"#,
            r#"{"access_token":"private-token""#,
        ] {
            for status in [StatusCode::BAD_REQUEST, StatusCode::OK] {
                let error = parse_token_response(status, body).unwrap_err();
                assert!(!error.contains("private-"));
            }
        }
    }
}
