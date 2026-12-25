use super::fs_safety::{ensure_safe_existing_ancestors, reject_path_redirector};
use super::maintenance::{acquire_savedata_backup_operation_lock, resolve_savedata_backup_root};
use crate::entity::identity::EntityId;
use sea_orm::DatabaseConnection;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{State, command};
use uuid::Uuid;

#[derive(Debug, Serialize)]
pub struct SavedataRecord {
    pub game_id: Uuid,
    pub file: String,
    pub backup_time: i64,
    pub file_size: u64,
    pub format_version: i32,
}

fn parse_name(file: &str) -> Option<(i32, i64)> {
    let stem = file.strip_suffix(".7z")?;
    let (version, id) = stem.strip_prefix("v1_").map_or((2, stem), |id| (1, id));
    let (time, utc) = crate::backup::common::parse_backup_stamp(id)?;
    utc.then(|| (version, time.and_utc().timestamp()))
}

pub(super) fn is_backup_name(file: &str) -> bool {
    parse_name(file).is_some()
}

fn inspect_file(dir: &Path, game_id: Uuid, file: &str) -> Result<SavedataRecord, String> {
    let (format_version, backup_time) = parse_name(file).ok_or("无效的存档备份文件名")?;
    let path = dir.join(file);
    let metadata = fs::symlink_metadata(&path).map_err(|e| format!("无法访问备份文件: {e}"))?;
    reject_path_redirector(&metadata, &path)?;
    if !metadata.is_file() {
        return Err("备份必须是普通文件".into());
    }
    Ok(SavedataRecord {
        game_id,
        file: file.into(),
        backup_time,
        file_size: metadata.len(),
        format_version,
    })
}

pub(super) fn checked_backup(
    root: &Path,
    game_id: Uuid,
    file: &str,
) -> Result<(PathBuf, i32), String> {
    let dir = root.join(game_id.to_string());
    ensure_safe_existing_ancestors(&dir)?;
    let record = inspect_file(&dir, game_id, file)?;
    Ok((dir.join(file), record.format_version))
}

pub(super) fn scan(dir: &Path, game_id: Uuid) -> Result<Vec<SavedataRecord>, String> {
    ensure_safe_existing_ancestors(dir)?;
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取存档备份目录失败 {}: {e}", dir.display())),
    };
    let mut records = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取存档备份失败: {e}"))?;
        let Ok(file) = entry.file_name().into_string() else {
            continue;
        };
        if !is_backup_name(&file) {
            continue;
        }
        match inspect_file(dir, game_id, &file) {
            Ok(record) => records.push(record),
            Err(error) => log::warn!("跳过无法验证的备份 game_id={game_id} file={file}: {error}"),
        }
    }
    records.sort_by(|a, b| {
        b.backup_time
            .cmp(&a.backup_time)
            .then_with(|| b.file.cmp(&a.file))
    });
    Ok(records)
}

pub(crate) async fn list_backups(
    db: &DatabaseConnection,
    game_id: Uuid,
) -> Result<Vec<SavedataRecord>, String> {
    let _guard = acquire_savedata_backup_operation_lock().await;
    crate::backup::common::ensure_database_backup_available()?;
    let dir = resolve_savedata_backup_root(db)
        .await?
        .join(game_id.to_string());
    tokio::task::spawn_blocking(move || scan(&dir, game_id))
        .await
        .map_err(|e| format!("扫描存档备份失败: {e}"))?
}

#[command]
pub async fn delete_savedata_backup(
    db: State<'_, DatabaseConnection>,
    game_id: EntityId,
    file: String,
) -> Result<(), String> {
    let _guard = acquire_savedata_backup_operation_lock().await;
    crate::backup::common::ensure_database_backup_available()?;
    let root = resolve_savedata_backup_root(&db).await?;
    tokio::task::spawn_blocking(move || {
        let (path, _) = checked_backup(&root, game_id.0, &file)?;
        fs::remove_file(path).map_err(|e| format!("删除存档备份失败: {e}"))
    })
    .await
    .map_err(|e| format!("删除存档备份任务失败: {e}"))?
}

#[command]
pub async fn open_savedata_backup_folder(
    db: State<'_, DatabaseConnection>,
    game_id: EntityId,
) -> Result<(), String> {
    let _guard = acquire_savedata_backup_operation_lock().await;
    crate::backup::common::ensure_database_backup_available()?;
    let dir = resolve_savedata_backup_root(&db)
        .await?
        .join(game_id.0.to_string());
    let path = tokio::task::spawn_blocking(move || {
        ensure_safe_existing_ancestors(&dir)?;
        fs::create_dir_all(&dir).map_err(|e| format!("创建存档备份目录失败: {e}"))?;
        Ok::<_, String>(dir)
    })
    .await
    .map_err(|e| format!("创建存档备份目录任务失败: {e}"))??;
    crate::utils::fs::open_directory(path.to_string_lossy().into_owned()).await
}
