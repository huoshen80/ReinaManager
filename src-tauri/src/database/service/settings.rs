use crate::database::dto::UpdateSettingsData;
use crate::database::repository::settings_repository::SettingsRepository;
use crate::entity::user;
use sea_orm::DatabaseConnection;

pub(crate) async fn get_all_settings_data(db: &DatabaseConnection) -> Result<user::Model, String> {
    SettingsRepository::get_all_settings(db)
        .await
        .map_err(|e| format!("获取所有设置失败: {}", e))
}

pub(crate) async fn update_settings_data(
    db: &DatabaseConnection,
    data: UpdateSettingsData,
) -> Result<(), String> {
    let data = data.cleaned();
    SettingsRepository::update_settings(db, data)
        .await
        .map_err(|e| format!("更新设置失败: {e}"))
}
