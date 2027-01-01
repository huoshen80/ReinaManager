use super::archive::{inspect_archive_snapshot, local_latest_mtime, local_matches_snapshot};
use super::maintenance::{acquire_savedata_backup_operation_lock, resolve_savedata_backup_root};
use crate::database::repository::games_repository::GamesRepository;
use crate::utils::fs::resolve_game_save_path;
use sea_orm::DatabaseConnection;
use serde::Serialize;
use std::fs;
use std::path::Path;
use tauri::{State, command};

const MTIME_TOLERANCE_SECS: i64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PreLaunchSavedataCheckStatus {
    Ok,
    LocalMissing,
    LocalOlder,
    UnsyncedDiff,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreLaunchSavedataCheckResult {
    pub status: PreLaunchSavedataCheckStatus,
    pub backup_id: Option<i32>,
    pub backup_file: Option<String>,
    pub backup_time: Option<i64>,
    pub backup_content_mtime: Option<i64>,
    pub local_mtime: Option<i64>,
}

impl PreLaunchSavedataCheckResult {
    fn ok() -> Self {
        Self {
            status: PreLaunchSavedataCheckStatus::Ok,
            backup_id: None,
            backup_file: None,
            backup_time: None,
            backup_content_mtime: None,
            local_mtime: None,
        }
    }
}

#[command]
pub async fn check_savedata_before_launch(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
    last_synced_backup_id: Option<i32>,
) -> Result<PreLaunchSavedataCheckResult, String> {
    let _operation_guard = acquire_savedata_backup_operation_lock().await;
    let Some(game) = GamesRepository::find_by_id(&db, game_id)
        .await
        .map_err(|error| format!("读取游戏信息失败: {error}"))?
    else {
        return Ok(PreLaunchSavedataCheckResult::ok());
    };
    let Some(savepath) = game
        .savepath
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(PreLaunchSavedataCheckResult::ok());
    };

    let records = GamesRepository::get_savedata_records(&db, game_id)
        .await
        .map_err(|error| format!("读取存档备份记录失败: {error}"))?;
    if records.is_empty() {
        return Ok(PreLaunchSavedataCheckResult::ok());
    }

    let backup_root = resolve_savedata_backup_root(&db).await?;
    let game_backup_dir = backup_root.join(format!("game_{game_id}"));
    let Some((latest, backup_file_path)) = records.into_iter().find_map(|record| {
        let path = game_backup_dir.join(&record.file);
        path.is_file().then_some((record, path))
    }) else {
        return Ok(PreLaunchSavedataCheckResult::ok());
    };

    let local_path = match resolve_game_save_path(savepath, game.localpath.as_deref()) {
        Ok(path) => path,
        Err(error) => {
            log::warn!("启动前检查解析存档路径失败 game_id={game_id}: {error}");
            return Ok(PreLaunchSavedataCheckResult::ok());
        }
    };

    tokio::task::spawn_blocking(move || {
        evaluate_prelaunch_savedata(
            &local_path,
            &backup_file_path,
            latest.id,
            &latest.file,
            latest.backup_time,
            last_synced_backup_id,
        )
    })
    .await
    .map_err(|error| format!("启动前检查任务异常退出: {error}"))?
}

fn evaluate_prelaunch_savedata(
    local_path: &Path,
    backup_file_path: &Path,
    backup_id: i32,
    backup_file: &str,
    backup_time: i64,
    last_synced_backup_id: Option<i32>,
) -> Result<PreLaunchSavedataCheckResult, String> {
    let snapshot = inspect_archive_snapshot(backup_file_path)?;
    let backup_content_mtime = snapshot.latest_mtime.or(Some(backup_time));
    let build_result = |status, local_mtime| PreLaunchSavedataCheckResult {
        status,
        backup_id: Some(backup_id),
        backup_file: Some(backup_file.to_string()),
        backup_time: Some(backup_time),
        backup_content_mtime,
        local_mtime,
    };

    let metadata = match fs::symlink_metadata(local_path) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("读取本地存档状态失败: {error}")),
    };

    let Some(metadata) = metadata else {
        return Ok(build_result(
            PreLaunchSavedataCheckStatus::LocalMissing,
            None,
        ));
    };
    if metadata.is_dir() && !snapshot.files.is_empty() {
        let is_empty = fs::read_dir(local_path)
            .map_err(|error| format!("读取本地存档目录失败: {error}"))?
            .next()
            .is_none();
        if is_empty {
            return Ok(build_result(
                PreLaunchSavedataCheckStatus::LocalMissing,
                None,
            ));
        }
    }

    if local_matches_snapshot(local_path, &snapshot)? {
        return Ok(PreLaunchSavedataCheckResult::ok());
    }

    let local_mtime = local_latest_mtime(local_path)?;
    // 保留 2 秒容差以兼容 FAT32/exFAT 与 7z FILETIME 精度差异。
    if let (Some(local_ts), Some(backup_ts)) = (local_mtime, backup_content_mtime)
        && local_ts + MTIME_TOLERANCE_SECS < backup_ts
    {
        return Ok(build_result(
            PreLaunchSavedataCheckStatus::LocalOlder,
            local_mtime,
        ));
    }

    if last_synced_backup_id != Some(backup_id) {
        return Ok(build_result(
            PreLaunchSavedataCheckStatus::UnsyncedDiff,
            local_mtime,
        ));
    }

    Ok(PreLaunchSavedataCheckResult::ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::savedata::archive::create_savedata_archive;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "reina_prelaunch_{name}_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn write_with_mtime(path: &Path, content: &[u8], unix_secs: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(unix_secs))
            .unwrap();
    }

    #[test]
    fn evaluates_missing_empty_matching_older_unsynced_and_tolerance_cases() {
        let root = temp_root("cases");
        let source = root.join("source/SaveData");
        let archive = root.join("savedata_v2_1_test.7z");
        let base_ts = 1_700_000_100u64;
        write_with_mtime(&source.join("slot.dat"), b"backup-content", base_ts);
        create_savedata_archive(&source, &archive).unwrap();

        let local = root.join("local/SaveData");
        let missing =
            evaluate_prelaunch_savedata(&local, &archive, 10, "savedata_v2_1_test.7z", 999, None)
                .unwrap();
        assert_eq!(missing.status, PreLaunchSavedataCheckStatus::LocalMissing);

        fs::create_dir_all(&local).unwrap();
        let empty =
            evaluate_prelaunch_savedata(&local, &archive, 10, "savedata_v2_1_test.7z", 999, None)
                .unwrap();
        assert_eq!(empty.status, PreLaunchSavedataCheckStatus::LocalMissing);

        write_with_mtime(&local.join("slot.dat"), b"backup-content", base_ts - 100);
        let identical =
            evaluate_prelaunch_savedata(&local, &archive, 10, "savedata_v2_1_test.7z", 999, None)
                .unwrap();
        assert_eq!(identical.status, PreLaunchSavedataCheckStatus::Ok);

        write_with_mtime(&local.join("slot.dat"), b"older-local", base_ts - 10);
        let older = evaluate_prelaunch_savedata(
            &local,
            &archive,
            10,
            "savedata_v2_1_test.7z",
            999,
            Some(10),
        )
        .unwrap();
        assert_eq!(older.status, PreLaunchSavedataCheckStatus::LocalOlder);
        assert_eq!(older.backup_content_mtime, Some(base_ts as i64));

        // 2 秒容差内不视为更旧
        write_with_mtime(&local.join("slot.dat"), b"tol-local", base_ts - 2);
        let within_tolerance = evaluate_prelaunch_savedata(
            &local,
            &archive,
            10,
            "savedata_v2_1_test.7z",
            999,
            Some(10),
        )
        .unwrap();
        assert_eq!(within_tolerance.status, PreLaunchSavedataCheckStatus::Ok);

        // 新电脑时间更新但没有同步记录时应提示 unsynced_diff
        write_with_mtime(&local.join("slot.dat"), b"fresh-empty", base_ts + 50);
        let unsynced = evaluate_prelaunch_savedata(
            &local,
            &archive,
            10,
            "savedata_v2_1_test.7z",
            999,
            Some(9),
        )
        .unwrap();
        assert_eq!(unsynced.status, PreLaunchSavedataCheckStatus::UnsyncedDiff);

        // 本机已同步该备份且本地更新时直接启动
        let synced_newer = evaluate_prelaunch_savedata(
            &local,
            &archive,
            10,
            "savedata_v2_1_test.7z",
            999,
            Some(10),
        )
        .unwrap();
        assert_eq!(synced_newer.status, PreLaunchSavedataCheckStatus::Ok);

        fs::remove_dir_all(root).unwrap();
    }
}
