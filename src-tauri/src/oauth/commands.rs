use crate::entity::user::OAuthProvider;
use sea_orm::DatabaseConnection;
use serde::Deserialize;
use tauri::{AppHandle, State};

use super::{
    bgm_auth, hikarinagi_auth, nextmoe_auth,
    session::{self, Snapshot},
};

#[derive(Deserialize)]
#[serde(
    tag = "source",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ExchangeRequest {
    Bgm { code: String },
    Hikarinagi { code: String, code_verifier: String },
    Nextmoe { code: String, code_verifier: String },
}

#[derive(Deserialize)]
#[serde(
    tag = "source",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ProfileUpdate {
    Bgm {
        access_token: String,
        profile: bgm_auth::Profile,
    },
    Hikarinagi {
        access_token: String,
        profile: hikarinagi_auth::Profile,
    },
    Nextmoe {
        access_token: String,
        profile: nextmoe_auth::Profile,
    },
}

#[tauri::command]
pub async fn oauth_start_login(app: AppHandle, source: OAuthProvider) -> Result<String, String> {
    match source {
        OAuthProvider::Bgm => bgm_auth::start_login(app).await,
        OAuthProvider::Hikarinagi => hikarinagi_auth::start_login(app).await,
        OAuthProvider::Nextmoe => nextmoe_auth::start_login(app).await,
    }
}

#[tauri::command]
pub async fn oauth_cancel_login(source: OAuthProvider) -> Result<(), String> {
    match source {
        OAuthProvider::Bgm => bgm_auth::cancel_login().await,
        OAuthProvider::Hikarinagi => hikarinagi_auth::cancel_login().await,
        OAuthProvider::Nextmoe => nextmoe_auth::cancel_login().await,
    }
}

#[tauri::command]
pub async fn oauth_exchange_code(
    db: State<'_, DatabaseConnection>,
    request: ExchangeRequest,
) -> Result<Snapshot, String> {
    match request {
        ExchangeRequest::Bgm { code } => bgm_auth::exchange_code(&db, code).await,
        ExchangeRequest::Hikarinagi {
            code,
            code_verifier,
        } => hikarinagi_auth::exchange_code(&db, code, code_verifier).await,
        ExchangeRequest::Nextmoe {
            code,
            code_verifier,
        } => nextmoe_auth::exchange_code(&db, code, code_verifier).await,
    }
}

#[tauri::command]
pub async fn oauth_update_profile(
    db: State<'_, DatabaseConnection>,
    request: ProfileUpdate,
) -> Result<Option<Snapshot>, String> {
    match request {
        ProfileUpdate::Bgm {
            access_token,
            profile,
        } => bgm_auth::update_profile(&db, access_token, profile).await,
        ProfileUpdate::Hikarinagi {
            access_token,
            profile,
        } => hikarinagi_auth::update_profile(&db, access_token, profile).await,
        ProfileUpdate::Nextmoe {
            access_token,
            profile,
        } => nextmoe_auth::update_profile(&db, access_token, profile).await,
    }
}

#[tauri::command]
pub async fn oauth_get_session(
    db: State<'_, DatabaseConnection>,
    source: OAuthProvider,
    rejected_access_token: Option<String>,
    expected_generation: Option<u64>,
) -> Result<Snapshot, String> {
    session::get_session(&db, source, rejected_access_token, expected_generation).await
}

#[tauri::command]
pub async fn oauth_logout(
    db: State<'_, DatabaseConnection>,
    source: OAuthProvider,
    generation: Option<u64>,
    access_token: Option<String>,
) -> Result<Snapshot, String> {
    session::logout_session(&db, source, generation, access_token).await
}

#[tauri::command]
pub async fn bgm_oauth_login_token(
    db: State<'_, DatabaseConnection>,
    access_token: String,
) -> Result<Snapshot, String> {
    bgm_auth::login_token(&db, access_token).await
}
