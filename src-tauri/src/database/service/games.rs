use crate::database::dto::{BatchOperationResult, FullGameData, InsertGameData, UpdateGameData};
use crate::database::repository::games_repository::GamesRepository;
use crate::database::repository::games_repository::{GameType, SortOption, SortOrder};
use crate::entity::savedata;
use crate::game::album::{StagedAlbumDirectory, stage_game_album_directory};
use crate::game::cover::{assets, delete_game_cover_dir};
use sea_orm::DatabaseConnection;
use sea_orm::TransactionTrait;

fn validate_profile(
    switches: [Option<i32>; 3],
    status: Option<i32>,
    custom: Option<&crate::entity::custom_data::CustomData>,
    sources: &[crate::database::dto::UpsertGameSourceData],
) -> Result<(), String> {
    if switches.into_iter().flatten().any(|v| !matches!(v, 0 | 1)) {
        return Err("autosave、le_launch 和 magpie 只能为 0、1 或 null".into());
    }
    if status.is_some_and(|value| !(1..=5).contains(&value)) {
        return Err("游玩状态必须是 1 至 5 或 null".into());
    }
    if custom
        .and_then(|data| data.user_rating)
        .is_some_and(|rating| !(0.0..=10.0).contains(&rating))
    {
        return Err("个人评分必须在 0 至 10 之间".into());
    }
    // 来源快照由调用方提供；错误的展示字段类型会让 GUI 全库索引构建失败。
    for source in sources {
        let Some(data) = &source.data else { continue };
        let fields = data.as_object().ok_or("来源元数据必须是 JSON 对象")?;
        for (field, value) in fields {
            if value.is_null() {
                continue;
            }
            let valid = match field.as_str() {
                "image" | "name" | "name_cn" | "summary" | "developer" | "date" => {
                    value.is_string()
                }
                "tags" | "aliases" | "all_titles" => value
                    .as_array()
                    .is_some_and(|values| values.iter().all(serde_json::Value::is_string)),
                "rank" | "score" | "average_hours" => value.is_number(),
                "nsfw" => value.is_boolean(),
                _ => true,
            };
            if !valid {
                return Err(format!("来源 {} 的字段 {field} 类型无效", source.source));
            }
        }
    }
    Ok(())
}

fn validate_update(data: &UpdateGameData) -> Result<(), String> {
    if data.maxbackups.flatten().is_some_and(|count| count < 1) {
        return Err("最大备份数量不能小于 1".into());
    }
    validate_profile(
        [
            data.autosave.flatten(),
            data.le_launch.flatten(),
            data.magpie.flatten(),
        ],
        data.clear.flatten(),
        data.custom_data.as_ref().and_then(Option::as_ref),
        data.upsert_sources.as_deref().unwrap_or_default(),
    )
}

pub(crate) async fn insert_game_data(
    db: &DatabaseConnection,
    game: InsertGameData,
) -> Result<FullGameData, String> {
    validate_profile(
        [game.autosave, game.le_launch, game.magpie],
        game.clear,
        game.custom_data.as_ref(),
        &game.sources,
    )?;
    GamesRepository::insert(db, game)
        .await
        .map_err(|e| format!("插入游戏数据失败: {}", e))
}

pub(crate) async fn insert_games_data(
    db: &DatabaseConnection,
    games: Vec<InsertGameData>,
) -> Result<BatchOperationResult, String> {
    for game in &games {
        validate_profile(
            [game.autosave, game.le_launch, game.magpie],
            game.clear,
            game.custom_data.as_ref(),
            &game.sources,
        )?;
    }
    Ok(GamesRepository::insert_batch(db, games).await)
}

pub(crate) async fn get_game_data(
    db: &DatabaseConnection,
    id: i32,
) -> Result<Option<FullGameData>, String> {
    GamesRepository::find_by_id(db, id)
        .await
        .map_err(|e| format!("查询游戏数据失败: {}", e))
}

pub(crate) async fn find_all_games_data(
    db: &DatabaseConnection,
    game_type: GameType,
    sort_option: SortOption,
    sort_order: SortOrder,
) -> Result<Vec<FullGameData>, String> {
    GamesRepository::find_all(db, game_type, sort_option, sort_order)
        .await
        .map_err(|e| format!("获取游戏数据失败: {}", e))
}

pub(crate) async fn find_game_ids_data(
    db: &DatabaseConnection,
    game_type: GameType,
    sort_option: SortOption,
    sort_order: SortOrder,
) -> Result<Vec<i32>, String> {
    let (language, names) = if matches!(sort_option, SortOption::Namesort) {
        let settings = crate::database::preferences::DisplaySettings::read();
        (Some(settings.language.clone()), settings.names())
    } else {
        (None, Default::default())
    };
    GamesRepository::find_ids_with_name_preferences(
        db,
        game_type,
        sort_option,
        sort_order,
        language,
        names,
    )
    .await
    .map_err(|e| format!("获取游戏 ID 列表失败: {}", e))
}

pub(crate) async fn update_game_data(
    db: &DatabaseConnection,
    game_id: i32,
    updates: UpdateGameData,
) -> Result<FullGameData, String> {
    let _backup_guard = crate::backup::common::acquire_database_backup_operation_lock().await;
    persist_game_update(db, game_id, updates).await
}

/// 字段补丁必须在共用锁内读取和保存，避免覆盖同时发生的资料编辑。
pub(crate) async fn update_game_fields(
    db: &DatabaseConnection,
    game_id: i32,
    mut updates: UpdateGameData,
    custom_patch: Option<serde_json::Map<String, serde_json::Value>>,
) -> Result<FullGameData, String> {
    let _backup_guard = crate::backup::common::acquire_database_backup_operation_lock().await;
    if let Some(patch) = custom_patch {
        let game = get_game_data(db, game_id)
            .await?
            .ok_or_else(|| "游戏不存在".to_string())?;
        let mut custom = serde_json::to_value(game.custom_data.unwrap_or_default())
            .map_err(|e| format!("读取自定义资料失败: {e}"))?;
        let object = custom.as_object_mut().ok_or("自定义资料格式无效")?;
        for (key, value) in patch {
            object.insert(key, value);
        }
        updates.custom_data = Some(Some(
            serde_json::from_value(custom).map_err(|e| format!("自定义资料格式无效: {e}"))?,
        ));
    }
    persist_game_update(db, game_id, updates).await
}

async fn persist_game_update(
    db: &DatabaseConnection,
    game_id: i32,
    mut updates: UpdateGameData,
) -> Result<FullGameData, String> {
    validate_update(&updates)?;
    if let Some(path) = updates.custom_cover_path.take() {
        let root = reina_path::get_base_data_dir()?.join("covers");
        save_game_with_custom_cover(db, &root, game_id, updates, path.as_deref()).await
    } else {
        let previous = if updates.upsert_sources.is_some() || updates.remove_sources.is_some() {
            assets::game_asset_paths(db, game_id as u32, Some("cloud")).await?
        } else {
            Vec::new()
        };
        let game = GamesRepository::update(db, game_id, updates)
            .await
            .map_err(|e| format!("更新游戏数据失败: {e}"))?;
        assets::clean_replaced_files(db, game_id as u32, previous).await;
        Ok(game)
    }
}

async fn save_game_with_custom_cover(
    db: &DatabaseConnection,
    root: &std::path::Path,
    game_id: i32,
    updates: UpdateGameData,
    image_path: Option<&str>,
) -> Result<FullGameData, String> {
    use crate::game::cover::{assets, custom::save_custom_cover};
    let previous = assets::game_asset_paths_at(db, game_id as u32, root, None).await?;
    let new_asset = if let Some(path) = image_path {
        let id = uuid::Uuid::now_v7().to_string();
        let extension = save_custom_cover(root, &id, std::path::Path::new(path)).await?;
        Some((id, extension))
    } else {
        None
    };
    let result = async {
        let transaction = db.begin().await.map_err(|e| e.to_string())?;
        assets::set_custom(
            &transaction,
            game_id as u32,
            new_asset
                .as_ref()
                .map(|(id, ext)| (id.as_str(), ext.as_str())),
        )
        .await?;
        let game = GamesRepository::update_aggregate(
            &transaction,
            game_id,
            updates.cleaned(),
            chrono::Utc::now().timestamp() as i32,
            &crate::database::preferences::DisplaySettings::read(),
        )
        .await
        .map_err(|e| e.to_string())?;
        transaction.commit().await.map_err(|e| e.to_string())?;
        Ok(game)
    }
    .await;
    // 提交成功后清旧图，失败则回收本次新图；清理前仍核对数据库关联。
    let obsolete = if result.is_ok() {
        previous
    } else if let Some((id, ext)) = new_asset {
        vec![assets::asset_path(root, "custom", &id, &ext)?]
    } else {
        Vec::new()
    };
    assets::clean_replaced_files_at(db, game_id as u32, obsolete, root).await;
    result
}

pub(crate) async fn delete_game_data(db: &DatabaseConnection, id: i32) -> Result<u64, String> {
    let _backup_guard = crate::backup::common::acquire_database_backup_operation_lock().await;
    let previous = crate::game::cover::assets::game_asset_paths(db, id as u32, None).await?;
    let album_stage = stage_game_album_directory(id).await?;
    let rows_affected = match GamesRepository::delete(db, id).await {
        Ok(result) => result.rows_affected,
        Err(error) => {
            if let Some(stage) = &album_stage {
                stage.restore().await;
            }
            return Err(format!("删除游戏失败: {error}"));
        }
    };

    if rows_affected > 0 {
        log::info!(
            "游戏删除成功 game_id={} rows_affected={}",
            id,
            rows_affected
        );
        if let Some(stage) = &album_stage
            && let Err(error) = stage.finish().await
        {
            log::warn!("清理游戏相册目录失败 game_id={id}: {error}");
        }
    } else if let Some(stage) = &album_stage {
        stage.restore().await;
    }

    if rows_affected > 0
        && let Err(err) = delete_game_cover_dir(id).await
    {
        log::warn!("删除游戏封面目录失败 game_id={}: {}", id, err);
    }

    crate::game::cover::assets::clean_replaced_files(db, id as u32, previous).await;
    Ok(rows_affected)
}

pub(crate) async fn require_games(db: &DatabaseConnection, ids: &[i32]) -> Result<(), String> {
    let found = GamesRepository::existing_ids(db, ids)
        .await
        .map_err(|error| format!("查询游戏 ID 失败: {error}"))?;
    if let Some(id) = ids.iter().find(|id| !found.contains(*id)) {
        return Err(format!("游戏不存在: {id}"));
    }
    Ok(())
}

pub(crate) async fn delete_games_data(
    db: &DatabaseConnection,
    ids: Vec<i32>,
) -> Result<u64, String> {
    let _backup_guard = crate::backup::common::acquire_database_backup_operation_lock().await;
    let mut previous_files = Vec::new();
    for id in &ids {
        previous_files.push((
            *id,
            crate::game::cover::assets::game_asset_paths(db, *id as u32, None).await?,
        ));
    }
    let mut album_stages: Vec<StagedAlbumDirectory> = Vec::new();
    for game_id in &ids {
        match stage_game_album_directory(*game_id).await {
            Ok(Some(stage)) => album_stages.push(stage),
            Ok(None) => {}
            Err(error) => {
                for stage in &album_stages {
                    stage.restore().await;
                }
                return Err(error);
            }
        }
    }
    let rows_affected = match GamesRepository::delete_many(db, ids.clone()).await {
        Ok(result) => result.rows_affected,
        Err(error) => {
            for stage in &album_stages {
                stage.restore().await;
            }
            return Err(format!("批量删除游戏失败: {error}"));
        }
    };
    let requested_count = ids.len();
    for (id, files) in previous_files {
        crate::game::cover::assets::clean_replaced_files(db, id as u32, files).await;
    }

    for game_id in ids {
        if let Err(err) = delete_game_cover_dir(game_id).await {
            log::warn!(
                "批量删除时清理游戏封面目录失败 game_id={}: {}",
                game_id,
                err
            );
        }
    }
    if rows_affected == 0 {
        for stage in &album_stages {
            stage.restore().await;
        }
    } else {
        for stage in &album_stages {
            if let Err(error) = stage.finish().await {
                log::warn!("批量删除时清理游戏相册目录失败: {error}");
            }
        }
    }

    log::info!(
        "批量删除游戏完成 requested_count={} rows_affected={}",
        requested_count,
        rows_affected
    );

    Ok(rows_affected)
}

pub(crate) async fn count_games_data(db: &DatabaseConnection) -> Result<u64, String> {
    GamesRepository::count(db)
        .await
        .map_err(|e| format!("获取游戏总数失败: {}", e))
}

pub(crate) async fn get_source_bindings_data(
    db: &DatabaseConnection,
    source: String,
) -> Result<Vec<(i32, String)>, String> {
    GamesRepository::get_source_bindings(db, &source)
        .await
        .map_err(|e| format!("获取 source ID 列表失败: {}", e))
}

pub(crate) async fn update_games_batch_data(
    db: &DatabaseConnection,
    updates: Vec<(i32, UpdateGameData)>,
) -> Result<Vec<FullGameData>, String> {
    let _backup_guard = crate::backup::common::acquire_database_backup_operation_lock().await;
    let mut previous = Vec::new();
    for (id, update) in &updates {
        validate_update(update)?;
        if update.upsert_sources.is_some() || update.remove_sources.is_some() {
            previous.push((
                *id,
                assets::game_asset_paths(db, *id as u32, Some("cloud")).await?,
            ));
        }
    }
    let games = GamesRepository::update_batch(db, updates)
        .await
        .map_err(|e| format!("批量更新数据失败: {e}"))?;
    for (id, paths) in previous {
        assets::clean_replaced_files(db, id as u32, paths).await;
    }
    Ok(games)
}

pub(crate) async fn get_savedata_count_data(
    db: &DatabaseConnection,
    game_id: i32,
) -> Result<u64, String> {
    GamesRepository::get_savedata_count(db, game_id)
        .await
        .map_err(|e| format!("获取备份数量失败: {}", e))
}

pub(crate) async fn get_savedata_records_data(
    db: &DatabaseConnection,
    game_id: i32,
) -> Result<Vec<savedata::Model>, String> {
    GamesRepository::get_savedata_records(db, game_id)
        .await
        .map_err(|e| format!("获取备份记录失败: {}", e))
}
#[cfg(test)]
mod cover_tests {
    use super::*;
    use crate::database::repository::games_repository::tests::{insert_data, setup_database};
    use crate::game::cover::assets::tests::{png, temporary_root};
    use sea_orm::ConnectionTrait;
    use std::path::PathBuf;

    async fn fixture() -> (DatabaseConnection, PathBuf, FullGameData) {
        let db = setup_database().await;
        let root = temporary_root();
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("selected.png");
        std::fs::write(&source, png()).unwrap();
        let game = GamesRepository::insert(&db, insert_data("custom", None, vec![]))
            .await
            .unwrap();
        let saved = save_game_with_custom_cover(
            &db,
            &root,
            game.id,
            UpdateGameData::default(),
            source.to_str(),
        )
        .await
        .unwrap();
        (db, root, saved)
    }

    #[tokio::test]
    async fn replace_and_remove_custom_cover_without_affecting_other_updates() {
        let (db, root, game) = fixture().await;
        let original = game.custom_cover.unwrap();
        let custom_dir = root.join("custom");
        assert_eq!(std::fs::read(custom_dir.join(&original)).unwrap(), png());
        let ordinary = GamesRepository::update(
            &db,
            game.id,
            UpdateGameData {
                custom_data: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(ordinary.custom_cover.as_deref(), Some(original.as_str()));

        let replacement = save_game_with_custom_cover(
            &db,
            &root,
            game.id,
            UpdateGameData {
                clear: Some(Some(1)),
                ..Default::default()
            },
            root.join("selected.png").to_str(),
        )
        .await
        .unwrap();
        assert_eq!(replacement.clear, Some(1));
        let reference = replacement.custom_cover.unwrap();
        assert_ne!(original, reference);
        assert!(!custom_dir.join(original).exists());
        assert_eq!(std::fs::read(custom_dir.join(&reference)).unwrap(), png());
        let removed =
            save_game_with_custom_cover(&db, &root, game.id, UpdateGameData::default(), None)
                .await
                .unwrap();
        assert!(removed.custom_cover.is_none());
        assert!(!custom_dir.join(reference).exists());
        assert!(root.join("selected.png").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn failed_save_preserves_profile_and_old_cover_and_cleans_new_file() {
        let (db, root, game) = fixture().await;
        let source = root.join("selected.png");
        std::fs::write(&source, b"invalid image").unwrap();
        assert!(
            save_game_with_custom_cover(
                &db,
                &root,
                game.id,
                UpdateGameData::default(),
                source.to_str()
            )
            .await
            .is_err()
        );
        std::fs::write(&source, png()).unwrap();
        db.execute_unprepared("CREATE TRIGGER reject_profile BEFORE UPDATE ON games BEGIN SELECT RAISE(ABORT, 'fixture failure'); END").await.unwrap();
        // 替换和移除都必须随资料事务一起回滚。
        for path in [source.to_str(), None] {
            assert!(
                save_game_with_custom_cover(
                    &db,
                    &root,
                    game.id,
                    UpdateGameData {
                        clear: Some(Some(1)),
                        ..Default::default()
                    },
                    path
                )
                .await
                .is_err()
            );
        }
        let unchanged = GamesRepository::find_by_id(&db, game.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(unchanged.custom_cover, game.custom_cover);
        assert_eq!(unchanged.clear, game.clear);
        assert!(
            root.join("custom")
                .join(game.custom_cover.unwrap())
                .is_file()
        );
        assert_eq!(std::fs::read_dir(root.join("custom")).unwrap().count(), 1);
        assert!(source.is_file());
        std::fs::remove_dir_all(root).unwrap();
    }
}
