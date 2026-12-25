use crate::backup::savedata;
use crate::database::repository::settings_repository::DbSettingsExt;
use crate::game::cover::assets::asset_path;
use crate::game::cover::custom::{custom_cover_extension, save_custom_cover};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use std::fs;
use std::path::Path;

use reina_path::{get_base_data_dir, get_base_data_dir_for_mode};

use crate::utils::fs::files_equal;

#[derive(Debug, Default)]
pub struct StartupMigrationResult {
    pub migrated_files: usize,
    pub replaced_files: usize,
    pub removed_legacy_files: usize,
    pub skipped: usize,
    pub executed: usize,
    pub failed_files: usize,
    pub scan_failures: usize,
}

pub async fn run_startup_migrations(
    db: &DatabaseConnection,
) -> Result<StartupMigrationResult, String> {
    // 只有本机启动可接管旧存档，失败仅写日志，不影响独立的封面迁移。
    if let Err(error) = m20261201_000003_migrate_savedata(db).await {
        log::warn!("旧存档迁移未完成: {error}");
    }
    let legacy_covers = get_base_data_dir_for_mode(true)?.join("covers");
    let current_covers = get_base_data_dir()?.join("covers");
    migrate_covers_at(db, &legacy_covers, &current_covers).await
}

pub(crate) async fn migrate_covers_at(
    db: &DatabaseConnection,
    legacy_covers: &Path,
    current_covers: &Path,
) -> Result<StartupMigrationResult, String> {
    let mut result = StartupMigrationResult::default();
    append_migration_result(
        &mut result,
        m20260326_000001_migrate_legacy_covers(legacy_covers, current_covers),
    )?;
    // 旧目录归集失败时停止，保留现场等待下次重试。
    append_migration_result(
        &mut result,
        m20261107_000002_migrate_cover_assets(db, current_covers).await,
    )?;
    Ok(result)
}

fn append_migration_result(
    aggregate: &mut StartupMigrationResult,
    result: Result<StartupMigrationResult, String>,
) -> Result<(), String> {
    let result = result?;
    aggregate.migrated_files += result.migrated_files;
    aggregate.replaced_files += result.replaced_files;
    aggregate.removed_legacy_files += result.removed_legacy_files;
    aggregate.skipped += result.skipped;
    aggregate.executed += result.executed;
    aggregate.failed_files += result.failed_files;
    aggregate.scan_failures += result.scan_failures;
    Ok(())
}

fn m20260326_000001_migrate_legacy_covers(
    legacy_covers_dir: &Path,
    current_covers_dir: &Path,
) -> Result<StartupMigrationResult, String> {
    if current_covers_dir == legacy_covers_dir || !legacy_covers_dir.exists() {
        return Ok(StartupMigrationResult {
            skipped: 1,
            ..Default::default()
        });
    }

    if !legacy_covers_dir.is_dir() {
        return Err(format!(
            "旧版 covers 路径不是目录: {}",
            legacy_covers_dir.display()
        ));
    }

    fs::create_dir_all(current_covers_dir).map_err(|e| {
        format!(
            "无法创建新的 covers 目录 {}: {}",
            current_covers_dir.display(),
            e
        )
    })?;

    let mut result = StartupMigrationResult {
        executed: 1,
        ..Default::default()
    };

    merge_covers_dir(legacy_covers_dir, current_covers_dir, &mut result)?;
    remove_dir_if_empty(legacy_covers_dir)?;

    log::info!(
        "旧版封面迁移明细 name=m20260326_000001_migrate_legacy_covers from={} to={} migrated={} replaced={} removed_legacy={}",
        legacy_covers_dir.display(),
        current_covers_dir.display(),
        result.migrated_files,
        result.replaced_files,
        result.removed_legacy_files
    );

    Ok(result)
}

fn merge_covers_dir(
    from_dir: &Path,
    to_dir: &Path,
    result: &mut StartupMigrationResult,
) -> Result<(), String> {
    for entry in fs::read_dir(from_dir)
        .map_err(|e| format!("读取 legacy covers 目录失败 {}: {}", from_dir.display(), e))?
    {
        let entry = entry.map_err(|e| format!("读取 legacy covers 项失败: {}", e))?;
        let from_path = entry.path();
        let to_path = to_dir.join(entry.file_name());

        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        if file_type.is_dir() {
            fs::create_dir_all(&to_path)
                .map_err(|e| format!("创建目标目录失败 {}: {}", to_path.display(), e))?;
            merge_covers_dir(&from_path, &to_path, result)?;
            remove_dir_if_empty(&from_path)?;
            continue;
        }

        if !file_type.is_file() {
            continue;
        }

        // 旧目录与现目录可能属于不同备份，时间戳不能证明归属。
        let duplicate = to_path.try_exists().map_err(|e| e.to_string())?;
        if !duplicate {
            let mut source = fs::File::open(&from_path).map_err(|e| e.to_string())?;
            let mut target = fs::File::create_new(&to_path).map_err(|e| e.to_string())?;
            if let Err(error) =
                std::io::copy(&mut source, &mut target).and_then(|_| target.sync_all())
            {
                drop(target);
                let _ = fs::remove_file(&to_path);
                return Err(format!("复制旧封面失败: {error}"));
            }
        }
        if !fs::symlink_metadata(&to_path)
            .map_err(|e| e.to_string())?
            .is_file()
            || !files_equal(&from_path, &to_path).map_err(|e| e.to_string())?
        {
            return Err(format!(
                "新旧封面冲突，保留双方文件: {} / {}",
                from_path.display(),
                to_path.display()
            ));
        }
        fs::remove_file(&from_path).map_err(|e| format!("清理已校验的旧封面失败: {e}"))?;
        if duplicate {
            result.removed_legacy_files += 1;
        } else {
            result.migrated_files += 1;
        }
    }
    Ok(())
}

fn remove_dir_if_empty(path: &Path) -> Result<(), String> {
    if !path.exists() || !path.is_dir() {
        return Ok(());
    }

    let mut entries = fs::read_dir(path)
        .map_err(|e| format!("检查目录是否为空失败 {}: {}", path.display(), e))?;

    if entries.next().is_none() {
        fs::remove_dir(path).map_err(|e| format!("删除空目录失败 {}: {}", path.display(), e))?;
    }

    Ok(())
}

async fn m20261107_000002_migrate_cover_assets(
    db: &DatabaseConnection,
    root: &Path,
) -> Result<StartupMigrationResult, String> {
    let mut result = StartupMigrationResult::default();
    let mut games = match tokio::fs::read_dir(root).await {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(result),
        Err(e) => return Err(e.to_string()),
    };

    while let Some(game) = games.next_entry().await.map_err(|e| e.to_string())? {
        let name = game.file_name().to_string_lossy().to_string();
        let Some(id) = name
            .strip_prefix("game_")
            .and_then(|id| id.parse::<u32>().ok())
        else {
            continue;
        };
        let scan = async {
            if !game.file_type().await.map_err(|e| e.to_string())?.is_dir() {
                return Ok::<_, String>(());
            }
            result.executed = 1;
            let mut entries = tokio::fs::read_dir(game.path())
                .await
                .map_err(|e| e.to_string())?;
            while let Some(entry) = entries.next_entry().await.map_err(|e| e.to_string())? {
                let migration = async {
                    if entry
                        .file_type()
                        .await
                        .map_err(|e| e.to_string())?
                        .is_file()
                    {
                        migrate_cover_file(db, root, id, &entry.path(), &mut result).await?;
                    }
                    Ok::<_, String>(())
                }
                .await;
                if let Err(error) = migration {
                    result.failed_files += 1;
                    log::warn!(
                        "封面迁移失败，保留旧文件 {}: {error}",
                        entry.path().display()
                    );
                }
            }
            drop(entries);
            if let Err(error) = remove_dir_if_empty(&game.path()) {
                log::warn!("清理旧封面空目录失败 {}: {error}", game.path().display());
            }
            Ok(())
        }
        .await;
        if let Err(error) = scan {
            result.scan_failures += 1;
            log::warn!("扫描旧封面目录失败 {}: {error}", game.path().display());
        }
    }
    Ok(result)
}

async fn migrate_cover_file(
    db: &DatabaseConnection,
    root: &Path,
    id: u32,
    path: &Path,
    result: &mut StartupMigrationResult,
) -> Result<(), String> {
    let file_name = path
        .file_name()
        .ok_or("旧封面路径缺少文件名")?
        .to_string_lossy()
        .to_string();
    if file_name.starts_with(&format!("cover_{id}_")) {
        // 按完整旧文件名匹配，不能仅凭游戏 ID 恢复已被用户替换或删除的封面。
        let row = db.query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Sqlite,
                    "SELECT id, extension FROM cover_assets WHERE kind = 'custom' AND legacy_filename = ?",
                    [file_name.into()],
                )).await.map_err(|e| e.to_string())?;
        if let Some(row) = row {
            let asset_id: String = row.try_get("", "id").map_err(|e| e.to_string())?;
            let extension: String = row.try_get("", "extension").map_err(|e| e.to_string())?;
            let target = asset_path(root, "custom", &asset_id, &extension)?;
            match tokio::fs::metadata(&target).await {
                Ok(metadata) if metadata.is_file() => {
                    // 迁移重入不覆盖已有图片；确认可识别后才清理旧副本。
                    custom_cover_extension(&target).await?;
                }
                Ok(_) => return Err(format!("封面目标不是文件: {}", target.display())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let actual_extension = save_custom_cover(root, &asset_id, path).await?;
                    // 旧文件后缀可能与内容不同，文件落盘后再纠正资产格式。
                    if actual_extension != extension {
                        db.execute_raw(Statement::from_sql_and_values(
                            DbBackend::Sqlite,
                            "UPDATE cover_assets SET extension = ? WHERE id = ?",
                            [actual_extension.into(), asset_id.into()],
                        ))
                        .await
                        .map_err(|e| e.to_string())?;
                    }
                    result.migrated_files += 1;
                }
                Err(e) => return Err(format!("检查封面失败 {}: {e}", target.display())),
            }
        }
        // 即使已更换封面，旧库回退仍可能需要原图。
        return Ok(());
    } else if !file_name.starts_with(&format!("cloud_cover_{id}.")) {
        return Ok(());
    }

    match tokio::fs::remove_file(path).await {
        Ok(()) => result.removed_legacy_files += 1,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("封面已处理，清理旧文件失败 {}: {e}", path.display()),
    }
    Ok(())
}

pub(crate) async fn m20261201_000003_migrate_savedata(
    db: &DatabaseConnection,
) -> Result<(), String> {
    let path = migration::savedata_migration_path(db)
        .await
        .map_err(|e| e.to_string())?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    savedata::reject_path_redirector(&metadata, &path)?;
    if !metadata.is_file() {
        return Err("存档迁移清单不是普通文件".into());
    }
    let plan: migration::SavedataMigration =
        serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("读取存档迁移清单失败: {e}"))?;
    let settings = db.get_settings().await?;
    // 清单可能来自回滚的事务或换库前的游戏库，不能依靠旧整数 ID 操作当前目录。
    let games = db
        .query_all_raw(Statement::from_string(
            DbBackend::Sqlite,
            "SELECT id FROM games",
        ))
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|r| r.try_get::<String>("", "id"))
        .collect::<Result<std::collections::HashSet<_>, _>>()
        .map_err(|e| e.to_string())?;
    if plan.save_root_path != settings.save_root_path
        || !plan.files.iter().any(|f| games.contains(&f.game_id))
    {
        log::warn!("旧存档迁移清单与当前库或备份目录不符，未操作存档");
        return fs::remove_file(path).map_err(|e| e.to_string());
    }
    let root =
        savedata::maintenance::resolve_configured_backup_root(settings.save_root_path_value())?;
    tokio::task::spawn_blocking(move || {
        let count = plan.files.len();
        let mut migrated = 0;
        for item in plan.files {
            let Ok(game_id) = crate::entity::identity::parse(&item.game_id) else {
                log::warn!("旧存档的游戏标识无效，跳过 game_{}", item.old_id);
                continue;
            };
            if !games.contains(&item.game_id) {
                log::warn!("旧存档对应的游戏已不存在，跳过 game_{}", item.old_id);
                continue;
            }
            match savedata::migrate_legacy_archive(
                &root,
                game_id,
                item.old_id,
                &item.file,
                item.size,
            ) {
                Ok(()) => migrated += 1,
                Err(e) => log::warn!(
                    "旧存档未迁移 game_{}/{} -> {game_id}: {e}",
                    item.old_id,
                    item.file
                ),
            }
        }
        log::info!("旧存档迁移结束 已迁移={migrated} 总数={count}");
        // 清单只用于中断恢复，完整遍历后不再重试单个失败文件。
        fs::remove_file(&path).map_err(|e| format!("清理存档迁移清单失败 {}: {e}", path.display()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::cover::assets::{
        clean_unused_covers_at, set_custom,
        tests::{database_with_custom_data, png, temporary_root},
        write_asset,
    };
    use sea_orm::TransactionTrait;

    async fn legacy_database() -> DatabaseConnection {
        database_with_custom_data(Some(r#"{"name":"保留","image":"png_123"}"#)).await
    }

    #[tokio::test]
    async fn failed_cover_does_not_stop_other_covers_and_retries_next_startup() {
        let db = legacy_database().await;
        let root = temporary_root();
        let second_id = uuid::Uuid::now_v7().to_string();
        db.execute_unprepared("INSERT INTO games(id) VALUES(2)")
            .await
            .unwrap();
        db.execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite,
            "INSERT INTO cover_assets(id, game_id, kind, extension, legacy_filename) VALUES(?,2,'custom','png','cover_2_png_123')",
            [second_id.clone().into()])).await.unwrap();
        for id in [1, 2] {
            fs::create_dir_all(root.join(format!("game_{id}"))).unwrap();
        }
        let broken = root.join("game_1/cover_1_png_123");
        let valid = root.join("game_2/cover_2_png_123");
        fs::write(&broken, b"invalid image").unwrap();
        fs::write(&valid, png()).unwrap();
        let result = migrate_covers_at(&db, &root, &root).await.unwrap();
        assert_eq!(result.failed_files, 1);
        assert_eq!(result.scan_failures, 0);
        assert_eq!(result.migrated_files, 1);
        assert!(broken.exists());
        assert!(valid.is_file());
        assert_eq!(
            fs::read(asset_path(&root, "custom", &second_id, "png").unwrap()).unwrap(),
            png()
        );
        fs::write(&broken, png()).unwrap();
        assert_eq!(
            migrate_covers_at(&db, &root, &root)
                .await
                .unwrap()
                .failed_files,
            0
        );
        assert!(broken.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn locked_original_is_retained_after_repeated_startups() {
        use std::os::windows::fs::OpenOptionsExt;
        let db = legacy_database().await;
        let root = temporary_root();
        let old = root.join("game_1/cover_1_png_123");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, png()).unwrap();
        // 允许读取但拒绝删除，模拟其他程序占用旧文件。
        let guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&old)
            .unwrap();
        let result = migrate_covers_at(&db, &root, &root).await.unwrap();
        assert_eq!(result.failed_files, 0);
        assert_eq!(result.scan_failures, 0);
        assert_eq!(result.migrated_files, 1);
        assert!(old.exists());
        assert!(custom_path(&db, &root).await.exists());
        drop(guard);
        migrate_covers_at(&db, &root, &root).await.unwrap();
        assert!(old.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn compresses_large_legacy_cover_and_resumes_after_database_failure() {
        let db = legacy_database().await;
        let root = temporary_root();
        let old = root.join("game_1/cover_1_png_123");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, png()).unwrap();
        // 旧版未限制大小；使用带尾部填充的有效 PNG 验证超过原上传限制的迁移。
        fs::OpenOptions::new()
            .write(true)
            .open(&old)
            .unwrap()
            .set_len(33 * 1024 * 1024)
            .unwrap();
        let original_target = custom_path(&db, &root).await;
        let compressed_target = original_target.with_extension("webp");
        db.execute_unprepared("CREATE TRIGGER reject_format BEFORE UPDATE ON cover_assets BEGIN SELECT RAISE(ABORT, 'test failure'); END").await.unwrap();
        assert_eq!(
            migrate_covers_at(&db, &root, &root)
                .await
                .unwrap()
                .failed_files,
            1
        );
        assert!(old.is_file());
        assert_eq!(custom_path(&db, &root).await, original_target);
        let compressed = fs::read(&compressed_target).unwrap();
        assert_eq!(
            image::load_from_memory(&compressed).unwrap().into_rgba8(),
            image::load_from_memory(&png()).unwrap().into_rgba8()
        );
        db.execute_unprepared("DROP TRIGGER reject_format")
            .await
            .unwrap();
        migrate_covers_at(&db, &root, &root).await.unwrap();
        assert_eq!(custom_path(&db, &root).await, compressed_target);
        assert_eq!(fs::read(&compressed_target).unwrap(), compressed);
        assert!(old.is_file());
        migrate_covers_at(&db, &root, &root).await.unwrap();
        assert_eq!(fs::read(compressed_target).unwrap(), compressed);
        fs::remove_dir_all(root).unwrap();
    }

    async fn custom_path(db: &DatabaseConnection, root: &Path) -> std::path::PathBuf {
        let row = db
            .query_one_raw(Statement::from_string(
                DbBackend::Sqlite,
                "SELECT id, extension FROM cover_assets WHERE game_id='01900000-0000-7000-8000-000000000001' AND kind='custom'",
            ))
            .await
            .unwrap()
            .unwrap();
        asset_path(
            root,
            "custom",
            &row.try_get::<String>("", "id").unwrap(),
            &row.try_get::<String>("", "extension").unwrap(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn late_restore_is_repeatable_and_never_revives_replaced_covers() {
        let db = legacy_database().await;
        let root = temporary_root();
        let target = custom_path(&db, &root).await;
        let data = db
            .query_one_raw(Statement::from_string(
                DbBackend::Sqlite,
                "SELECT custom_data FROM games WHERE id='01900000-0000-7000-8000-000000000001'",
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get::<String>("", "custom_data")
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&data).unwrap(),
            serde_json::json!({"name":"保留"})
        );
        migrate_covers_at(&db, &root, &root).await.unwrap();
        clean_unused_covers_at(&db, &root, true).await.unwrap();
        assert_eq!(custom_path(&db, &root).await, target);
        assert!(!target.exists());

        let old = root.join("game_1/cover_1_png_123");
        for attempt in 0..2 {
            fs::create_dir_all(old.parent().unwrap()).unwrap();
            let mut bytes = png();
            if attempt == 1 {
                bytes.extend_from_slice(b"older backup");
            }
            fs::write(&old, bytes).unwrap();
            migrate_covers_at(&db, &root, &root).await.unwrap();
            assert_eq!(fs::read(&target).unwrap(), png());
            assert!(old.is_file());
        }
        let (id, extension) = write_asset(&root, "custom", &png()).await.unwrap();
        let transaction = db.begin().await.unwrap();
        set_custom(
            &transaction,
            uuid::Uuid::parse_str("01900000-0000-7000-8000-000000000001").unwrap(),
            Some((&id, &extension)),
        )
        .await
        .unwrap();
        transaction.commit().await.unwrap();
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, png()).unwrap();
        migrate_covers_at(&db, &root, &root).await.unwrap();
        clean_unused_covers_at(&db, &root, true).await.unwrap();
        assert!(old.is_file());
        assert!(!target.exists());
        assert_eq!(
            custom_path(&db, &root).await,
            asset_path(&root, "custom", &id, &extension).unwrap()
        );
        assert!(custom_path(&db, &root).await.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_directory_conflict_keeps_both_versions() {
        let root = temporary_root();
        let legacy = root.join("legacy");
        let current = root.join("current");
        fs::create_dir_all(&legacy).unwrap();
        fs::create_dir_all(&current).unwrap();
        fs::write(current.join("cover.png"), b"current").unwrap();
        fs::write(legacy.join("cover.png"), b"legacy").unwrap();
        assert!(m20260326_000001_migrate_legacy_covers(&legacy, &current).is_err());
        assert_eq!(fs::read(current.join("cover.png")).unwrap(), b"current");
        assert_eq!(fs::read(legacy.join("cover.png")).unwrap(), b"legacy");
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn directory_merge_failure_preserves_files_and_resumes_before_conversion() {
        let db = legacy_database().await;
        let root = temporary_root();
        let legacy = root.join("legacy");
        let current = root.join("current");
        fs::create_dir_all(legacy.join("game_1")).unwrap();
        fs::create_dir_all(current.join("game_2")).unwrap();
        fs::write(legacy.join("game_1/cover_1_png_123"), png()).unwrap();
        fs::write(current.join("game_1"), b"blocked directory").unwrap();
        fs::write(current.join("game_2/cloud_cover_2.png"), png()).unwrap();
        assert!(migrate_covers_at(&db, &legacy, &current).await.is_err());
        assert!(legacy.join("game_1/cover_1_png_123").is_file());
        assert!(current.join("game_2/cloud_cover_2.png").is_file());
        assert!(!current.join("custom").exists());
        fs::remove_file(current.join("game_1")).unwrap();
        migrate_covers_at(&db, &legacy, &current).await.unwrap();
        assert!(!legacy.exists());
        assert!(current.join("game_1/cover_1_png_123").is_file());
        assert!(!current.join("game_2").exists());
        assert_eq!(fs::read(custom_path(&db, &current).await).unwrap(), png());
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn failed_copy_keeps_source_and_cleanup_only_removes_cloud_cache() {
        // 旧后缀和实际内容不一致，也要使用同一 UUID 正确恢复。
        let db = database_with_custom_data(Some(r#"{"image":"jpeg_123"}"#)).await;
        let root = temporary_root();
        let old = root.join("game_1/cover_1_jpeg_123");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, b"invalid image").unwrap();
        assert_eq!(
            migrate_covers_at(&db, &root, &root)
                .await
                .unwrap()
                .failed_files,
            1
        );
        assert!(old.is_file());
        let target = custom_path(&db, &root).await;
        let partial = target.with_extension("part");
        fs::create_dir_all(&partial).unwrap();
        fs::write(&old, png()).unwrap();
        assert_eq!(
            migrate_covers_at(&db, &root, &root)
                .await
                .unwrap()
                .failed_files,
            1
        );
        assert!(old.is_file());
        fs::remove_dir(&partial).unwrap();
        db.execute_unprepared("CREATE TRIGGER reject_format BEFORE UPDATE ON cover_assets BEGIN SELECT RAISE(ABORT, 'test failure'); END").await.unwrap();
        assert_eq!(
            migrate_covers_at(&db, &root, &root)
                .await
                .unwrap()
                .failed_files,
            1
        );
        assert!(old.is_file());
        assert_eq!(fs::read(target.with_extension("png")).unwrap(), png());
        db.execute_unprepared("DROP TRIGGER reject_format")
            .await
            .unwrap();
        let mut restored_again = png();
        restored_again.extend_from_slice(b"another backup");
        fs::write(&old, restored_again).unwrap();
        for directory in ["game_2", "game_3", "game_4", "other"] {
            fs::create_dir_all(root.join(directory)).unwrap();
        }
        for file in [
            "game_2/cover_2_png_123",
            "game_2/cloud_cover_2.jpg",
            "game_4/notes.txt",
            "game_4/cover_40_png_123",
            "other/cloud_cover_1.png",
        ] {
            fs::write(root.join(file), b"leftover").unwrap();
        }
        migrate_covers_at(&db, &root, &root).await.unwrap();
        let actual_target = target.with_extension("png");
        assert_eq!(custom_path(&db, &root).await, actual_target);
        assert_eq!(fs::read(actual_target).unwrap(), png());
        assert!(old.is_file());
        assert!(root.join("game_2/cover_2_png_123").is_file());
        assert!(!root.join("game_2/cloud_cover_2.jpg").exists());
        assert!(!root.join("game_3").exists());
        for file in [
            "game_4/notes.txt",
            "game_4/cover_40_png_123",
            "other/cloud_cover_1.png",
        ] {
            assert!(root.join(file).is_file());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
