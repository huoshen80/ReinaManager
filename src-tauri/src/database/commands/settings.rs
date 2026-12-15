use crate::database::dto::UpdateSettingsData;
use crate::database::service;
use crate::entity::user;
use sea_orm::DatabaseConnection;
use tauri::State;

/// 获取所有设置
#[tauri::command]
pub async fn get_all_settings(db: State<'_, DatabaseConnection>) -> Result<user::Model, String> {
    service::get_all_settings_data(&db).await
}

/// 批量更新设置
#[tauri::command]
pub async fn update_settings(
    db: State<'_, DatabaseConnection>,
    data: UpdateSettingsData,
) -> Result<(), String> {
    service::update_settings_data(&db, data).await
}

#[tauri::command]
pub(crate) fn initialize_shared_preferences(
    app: tauri::AppHandle,
    legacy: serde_json::Value,
) -> Result<crate::database::preferences::Preferences, String> {
    service::save_preferences_data(&app, service::PreferenceWrite::Initialize(legacy))
}

#[tauri::command]
pub(crate) fn save_shared_preferences(
    app: tauri::AppHandle,
    preferences: serde_json::Value,
) -> Result<crate::database::preferences::Preferences, String> {
    service::save_preferences_data(&app, service::PreferenceWrite::Save(preferences))
}
