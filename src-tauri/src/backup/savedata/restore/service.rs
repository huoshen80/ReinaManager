use super::super::files::checked_backup;
use super::common::RestoreSavedataResult;
use super::{legacy, rooted};
use crate::backup::savedata::maintenance::{
    acquire_savedata_backup_operation_lock, resolve_savedata_backup_root,
};
use sea_orm::DatabaseConnection;
use sevenz_rust2::{ArchiveReader, Password};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use tauri::{State, command};

static RESTORE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[command]
pub async fn restore_savedata_backup(
    db: State<'_, DatabaseConnection>,
    game_id: crate::entity::identity::EntityId,
    file: String,
    target_path: String,
) -> Result<RestoreSavedataResult, String> {
    let game_id = game_id.0;
    let _operation_guard = acquire_savedata_backup_operation_lock().await;
    crate::backup::common::ensure_database_backup_available()?;
    let backup_root = resolve_savedata_backup_root(&db).await?;
    let target_path = reina_path::resolve_user_path(&target_path)
        .map_err(|error| format!("恢复目标路径解析失败: {error}"))?;
    tokio::task::spawn_blocking(move || {
        let (path, format_version) = checked_backup(&backup_root, game_id, &file)?;
        restore_sync(&path, &target_path, format_version)
    })
    .await
    .map_err(|error| format!("恢复任务异常退出: {error}"))?
}

pub(super) fn restore_sync(
    backup_path: &Path,
    target_path: &Path,
    format_version: i32,
) -> Result<RestoreSavedataResult, String> {
    if !target_path.is_absolute()
        || target_path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("恢复目标路径必须是绝对路径".to_string());
    }
    let _guard = RESTORE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "恢复锁已损坏".to_string())?;
    let mut reader = ArchiveReader::open(backup_path, Password::empty())
        .map_err(|error| format!("打开备份失败: {error}"))?;
    match format_version {
        1 => legacy::restore(&mut reader, target_path),
        2 => rooted::restore(&mut reader, target_path),
        _ => Err(format!("不支持的存档格式版本: {format_version}")),
    }
}

pub(super) fn remove_staging(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("清理存档恢复临时目录失败 {}: {error}", path.display());
    }
}
