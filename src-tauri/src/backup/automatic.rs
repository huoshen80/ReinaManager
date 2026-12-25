use crate::backup::common::{
    BackupResult, acquire_database_backup_operation_lock, cleanup_auto_backup_batches,
    ensure_database_backup_available, mark_database_backup_unavailable, next_backup_id,
    resolve_backup_dir,
};
use crate::backup::database::backup_data_archive_to;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};
use tauri::{State, command};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoBackupTrigger {
    Scheduled,
    Exit,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoBackupRequest {
    pub trigger: AutoBackupTrigger,
    pub max_auto_backups: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoBackupResult {
    pub batch_id: String,
    pub backup: BackupResult,
    pub warnings: Vec<String>,
}

/// 创建完整数据自动备份，并按批次清理历史备份。
#[command]
pub async fn create_auto_backup(
    request: AutoBackupRequest,
    db: State<'_, DatabaseConnection>,
) -> Result<AutoBackupResult, String> {
    // 冷备份必须先等 CLI 完成，不能持有其写入也需要的备份锁。
    let _cli_guard = if matches!(request.trigger, AutoBackupTrigger::Exit) {
        Some(crate::cli::pause_database().await)
    } else {
        None
    };
    let _operation_guard = acquire_database_backup_operation_lock().await;
    ensure_database_backup_available()?;

    let backup_dir = resolve_backup_dir(&db).await?;
    let timestamp = chrono::Utc::now()
        .format(reina_path::BACKUP_UTC_FORMAT)
        .to_string();
    let batch_id = next_backup_id(
        &backup_dir,
        &timestamp,
        &[
            ("reina_manager_auto_", ".db"),
            ("custom_covers_auto_", ".7z"),
            ("reina_data_auto_", ".7z"),
        ],
    )?;
    let cold_database_path = match request.trigger {
        AutoBackupTrigger::Scheduled => None,
        AutoBackupTrigger::Exit => Some(reina_path::get_db_path()?),
    };
    let mut warnings = Vec::new();

    if cold_database_path.is_some() {
        // 已持有独占许可，保留 CLI 连接到退出事件，以便通知发起退出的客户端。
        db.inner()
            .clone()
            .close()
            .await
            .map_err(|e| format!("关闭数据库连接失败: {e}"))?;
        mark_database_backup_unavailable();
    }
    let backup = backup_data_archive_to(
        &db,
        &[&reina_path::get_base_data_dir()?.join("covers")],
        &backup_dir.join(format!("reina_data_auto_{batch_id}.7z")),
        cold_database_path.as_deref(),
        false,
    )
    .await?;

    if let Some(warning) = &backup.warning {
        warnings.push(warning.clone());
    }
    if let Err(error) = cleanup_auto_backup_batches(&backup_dir, request.max_auto_backups) {
        log::warn!("自动备份批次 {batch_id} 已创建，但清理旧批次失败: {error}");
        warnings.push(format!("清理旧自动备份失败: {error}"));
    }

    log::info!(
        "自动备份批次创建成功 batch_id={} trigger={:?}",
        batch_id,
        request.trigger
    );

    Ok(AutoBackupResult {
        batch_id,
        backup,
        warnings,
    })
}
