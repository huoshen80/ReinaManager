use super::archive::create_savedata_archive;
use super::files::scan;
use super::fs_safety::ensure_safe_existing_ancestors;
use super::maintenance::{acquire_savedata_backup_operation_lock, resolve_savedata_backup_root};
use crate::database::repository::games_repository::GamesRepository;
use chrono::Utc;
use sea_orm::DatabaseConnection;
use serde::Serialize;
use std::fs;
use std::path::Path;
use tauri::{State, command};

#[derive(Debug, Serialize)]
pub struct BackupInfo {
    pub folder_name: String,
    pub backup_time: i64,
    pub file_size: u64,
    pub backup_path: String,
}

/// 创建带根对象的 V2 游戏存档备份。
#[command]
pub async fn create_savedata_backup(
    db: State<'_, DatabaseConnection>,
    game_id: crate::entity::identity::EntityId,
    source_path: String,
) -> Result<BackupInfo, String> {
    let game_id = game_id.0;
    let _operation_guard = acquire_savedata_backup_operation_lock().await;
    crate::backup::common::ensure_database_backup_available()?;
    let source_path = reina_path::resolve_user_path(&source_path)
        .map_err(|error| format!("存档路径解析失败: {error}"))?;
    let game = GamesRepository::find_by_id(&db, game_id)
        .await
        .map_err(|e| format!("获取游戏失败: {e}"))?
        .ok_or("游戏不存在")?;
    let dir = resolve_savedata_backup_root(&db)
        .await?
        .join(game_id.to_string());
    tokio::task::spawn_blocking(move || {
        let now = Utc::now();
        ensure_safe_existing_ancestors(&dir)?;
        let file = reina_path::next_backup_filename(
            &dir,
            "",
            &now.format(reina_path::BACKUP_UTC_FORMAT).to_string(),
            ".7z",
        )?;
        let path = dir.join(&file);
        let file_size = create_savedata_archive(&source_path, &path)
            .map_err(|e| format!("创建存档归档失败: {e}"))?;
        if let Err(error) = cleanup_old_backups(&dir, game_id, &file, game.maxbackups.unwrap_or(20))
        {
            log::warn!("新备份已创建，但清理旧备份失败 game_id={game_id}: {error}");
        }
        Ok(BackupInfo {
            folder_name: file,
            backup_time: now.timestamp(),
            file_size,
            backup_path: path.to_string_lossy().into_owned(),
        })
    })
    .await
    .map_err(|error| format!("备份任务异常退出: {error}"))?
}

fn cleanup_old_backups(
    dir: &Path,
    game_id: uuid::Uuid,
    protected: &str,
    limit: i32,
) -> Result<(), String> {
    if limit < 1 {
        return Err("最大备份数量无效".into());
    }
    let records = scan(dir, game_id)?;
    if records.len() <= limit as usize {
        return Ok(());
    }
    // 新归档始终占一份，损坏或无法核验的文件不挤占可用备份的名额。
    let mut kept = 1;
    for record in records.into_iter().filter(|r| r.file != protected) {
        let path = dir.join(&record.file);
        if let Err(error) =
            super::archive::inspect::validate_for_cleanup(&path, record.format_version)
        {
            log::warn!("跳过无法验证的历史备份 {}: {error}", path.display());
            continue;
        }
        if kept < limit {
            kept += 1;
            continue;
        }
        fs::remove_file(&path).map_err(|e| format!("删除历史备份 {} 失败: {e}", record.file))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::savedata::files::checked_backup;
    use uuid::Uuid;

    #[test]
    fn same_second_backups_are_distinct_and_cleanup_only_removes_verified_archives() {
        let root = std::env::temp_dir().join(Uuid::now_v7().to_string());
        let game = Uuid::now_v7();
        let dir = root.join(game.to_string());
        fs::create_dir_all(&dir).unwrap();
        let save = root.join("slot.dat");
        fs::write(&save, b"data").unwrap();
        let stamp = "20261224_012345Z";
        let first = format!("{stamp}.7z");
        create_savedata_archive(&save, &dir.join(&first)).unwrap();
        let second = reina_path::next_backup_filename(&dir, "", stamp, ".7z").unwrap();
        create_savedata_archive(&save, &dir.join(&second)).unwrap();
        let foreign = "20261224_012346Z.7z";
        fs::write(dir.join(foreign), b"other").unwrap();
        let old = "v1_20251219_054139Z_001.7z";
        let source = root.join("saves");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("first.dat"), b"first").unwrap();
        fs::write(source.join("second.dat"), b"second").unwrap();
        crate::backup::archive::create_7z_archive(&source, &dir.join(old)).unwrap();
        let broken = "v1_20251218_054139Z.7z";
        fs::write(dir.join(broken), b"broken").unwrap();
        let files = scan(&dir, game).unwrap();
        assert_eq!(files.len(), 5);
        assert_eq!(files[3].file, old);
        assert_eq!(files[3].format_version, 1);
        assert_eq!(files[1].format_version, 2);
        assert_eq!(files[1].file, second);
        assert_eq!(files[2].file, first);
        assert!(checked_backup(&root, game, "../slot.dat").is_err());
        assert!(cleanup_old_backups(&dir, game, &second, 0).is_err());
        cleanup_old_backups(&dir, game, &second, 2).unwrap();
        assert!(!dir.join(old).exists());
        assert!(dir.join(&first).exists());
        cleanup_old_backups(&dir, game, &second, 1).unwrap();
        assert!(!dir.join(first).exists());
        for name in [second.as_str(), foreign, broken] {
            assert!(dir.join(name).is_file());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
