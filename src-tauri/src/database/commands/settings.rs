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
