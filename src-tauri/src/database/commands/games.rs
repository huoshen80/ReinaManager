use crate::database::display::SourcePriorities;
use crate::database::dto::{BatchOperationResult, FullGameData, InsertGameData, UpdateGameData};
use crate::database::repository::games_repository::{
    GameType, NameDisplayPreferences, SortOption, SortOrder,
};
use crate::database::service;
use crate::entity::savedata;
use sea_orm::DatabaseConnection;
use tauri::State;

/// 插入游戏数据（聚合架构）
#[tauri::command]
pub async fn insert_game(
    db: State<'_, DatabaseConnection>,
    game: InsertGameData,
    priorities: Option<SourcePriorities>,
) -> Result<FullGameData, String> {
    let priorities = priorities.unwrap_or_default().normalized();
    let mut result = service::insert_game_data(&db, game).await?;
    priorities.apply(std::iter::once(&mut result));
    Ok(result)
}

#[tauri::command]
pub async fn insert_games_batch(
    db: State<'_, DatabaseConnection>,
    games: Vec<InsertGameData>,
    priorities: Option<SourcePriorities>,
) -> Result<BatchOperationResult, String> {
    let priorities = priorities.unwrap_or_default().normalized();
    let mut result = service::insert_games_data(&db, games).await?;
    priorities.apply(&mut result.games);
    Ok(result)
}

/// 根据 ID 查询游戏数据
#[tauri::command]
pub async fn find_game_by_id(
    db: State<'_, DatabaseConnection>,
    id: i32,
    priorities: Option<SourcePriorities>,
) -> Result<Option<FullGameData>, String> {
    let priorities = priorities.unwrap_or_default().normalized();
    let mut result = service::get_game_data(&db, id).await?;
    priorities.apply(&mut result);
    Ok(result)
}

/// 获取所有游戏数据，支持按类型筛选和排序
#[tauri::command]
pub async fn find_all_games(
    db: State<'_, DatabaseConnection>,
    game_type: GameType,
    sort_option: SortOption,
    sort_order: SortOrder,
    language: Option<String>,
    prefer_original_name: Option<bool>,
    priorities: Option<SourcePriorities>,
) -> Result<Vec<FullGameData>, String> {
    let priorities = priorities.unwrap_or_default().normalized();
    let mut result = service::find_all_games_data(
        &db,
        game_type,
        sort_option,
        sort_order,
        language,
        NameDisplayPreferences {
            source_priority: priorities.title.clone(),
            prefer_original_name: prefer_original_name.unwrap_or_default(),
        },
    )
    .await?;
    priorities.apply(&mut result);
    Ok(result)
}

/// 只返回排序/筛选后的游戏 ID 列表
///
/// 前端已缓存完整游戏数据，切换排序/筛选时只需传输 ID 数组，
/// 避免数 MB 级 JSON 反复穿过 IPC 桥梁。
#[tauri::command]
pub async fn find_game_ids(
    db: State<'_, DatabaseConnection>,
    game_type: GameType,
    sort_option: SortOption,
    sort_order: SortOrder,
    language: Option<String>,
    name_preferences: Option<NameDisplayPreferences>,
) -> Result<Vec<i32>, String> {
    service::find_game_ids_data(
        &db,
        game_type,
        sort_option,
        sort_order,
        language,
        name_preferences,
    )
    .await
}

/// 更新游戏数据（聚合架构）
#[tauri::command]
pub async fn update_game(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
    updates: UpdateGameData,
    priorities: Option<SourcePriorities>,
) -> Result<FullGameData, String> {
    let priorities = priorities.unwrap_or_default().normalized();
    let mut result = service::update_game_data(&db, game_id, updates).await?;
    priorities.apply(std::iter::once(&mut result));
    Ok(result)
}

/// 删除游戏
#[tauri::command]
pub async fn delete_game(db: State<'_, DatabaseConnection>, id: i32) -> Result<u64, String> {
    service::delete_game_data(&db, id).await
}

/// 批量删除游戏
#[tauri::command]
pub async fn delete_games_batch(
    db: State<'_, DatabaseConnection>,
    ids: Vec<i32>,
) -> Result<u64, String> {
    service::delete_games_data(&db, ids).await
}

/// 获取游戏总数
#[tauri::command]
pub async fn count_games(db: State<'_, DatabaseConnection>) -> Result<u64, String> {
    service::count_games_data(&db).await
}

/// 获取指定 source 的全部游戏绑定
#[tauri::command]
pub async fn get_source_bindings(
    db: State<'_, DatabaseConnection>,
    source: String,
) -> Result<Vec<(i32, String)>, String> {
    service::get_source_bindings_data(&db, source).await
}

/// 批量更新游戏数据
///
/// 使用单个事务处理所有更新操作，性能远优于逐个更新
#[tauri::command]
pub async fn update_games_batch(
    db: State<'_, DatabaseConnection>,
    updates: Vec<(i32, UpdateGameData)>,
    priorities: Option<SourcePriorities>,
) -> Result<Vec<FullGameData>, String> {
    let priorities = priorities.unwrap_or_default().normalized();
    let mut result = service::update_games_batch_data(&db, updates).await?;
    priorities.apply(&mut result);
    Ok(result)
}

/// 获取指定游戏的备份数量
#[tauri::command]
pub async fn get_savedata_count(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
) -> Result<u64, String> {
    service::get_savedata_count_data(&db, game_id).await
}

/// 获取指定游戏的所有备份记录
#[tauri::command]
pub async fn get_savedata_records(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
) -> Result<Vec<savedata::Model>, String> {
    service::get_savedata_records_data(&db, game_id).await
}
