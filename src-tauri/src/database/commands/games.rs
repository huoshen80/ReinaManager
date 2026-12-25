use crate::backup::savedata::SavedataRecord;
use crate::database::dto::{BatchOperationResult, FullGameData, InsertGameData, UpdateGameData};
use crate::database::repository::games_repository::{GameType, SortOption, SortOrder};
use crate::database::service;
use crate::entity::identity::EntityId;
use sea_orm::DatabaseConnection;
use tauri::State;
use uuid::Uuid;

/// 插入游戏数据（聚合架构）
#[tauri::command]
pub async fn insert_game(
    db: State<'_, DatabaseConnection>,
    game: InsertGameData,
) -> Result<FullGameData, String> {
    service::insert_game_data(&db, game).await
}

#[tauri::command]
pub async fn insert_games_batch(
    db: State<'_, DatabaseConnection>,
    games: Vec<InsertGameData>,
) -> Result<BatchOperationResult, String> {
    service::insert_games_data(&db, games).await
}

/// 根据 ID 查询游戏数据
#[tauri::command]
pub async fn find_game_by_id(
    db: State<'_, DatabaseConnection>,
    id: EntityId,
) -> Result<Option<FullGameData>, String> {
    service::get_game_data(&db, id.0).await
}

/// 获取所有游戏数据，支持按类型筛选和排序
#[tauri::command]
pub async fn find_all_games(
    db: State<'_, DatabaseConnection>,
    game_type: GameType,
    sort_option: SortOption,
    sort_order: SortOrder,
) -> Result<Vec<FullGameData>, String> {
    service::find_all_games_data(&db, game_type, sort_option, sort_order).await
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
) -> Result<Vec<Uuid>, String> {
    service::find_game_ids_data(&db, game_type, sort_option, sort_order).await
}

/// 更新游戏数据（聚合架构）
#[tauri::command]
pub async fn update_game(
    db: State<'_, DatabaseConnection>,
    game_id: EntityId,
    updates: UpdateGameData,
) -> Result<FullGameData, String> {
    service::update_game_data(&db, game_id.0, updates).await
}

/// 删除游戏
#[tauri::command]
pub async fn delete_game(db: State<'_, DatabaseConnection>, id: EntityId) -> Result<u64, String> {
    service::delete_game_data(&db, id.0).await
}

/// 批量删除游戏
#[tauri::command]
pub async fn delete_games_batch(
    db: State<'_, DatabaseConnection>,
    ids: Vec<EntityId>,
) -> Result<u64, String> {
    service::delete_games_data(&db, ids.into_iter().map(|id| id.0).collect()).await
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
) -> Result<Vec<(Uuid, String)>, String> {
    service::get_source_bindings_data(&db, source).await
}

/// 批量更新游戏数据
///
/// 使用单个事务处理所有更新操作，性能远优于逐个更新
#[tauri::command]
pub async fn update_games_batch(
    db: State<'_, DatabaseConnection>,
    updates: Vec<(EntityId, UpdateGameData)>,
) -> Result<Vec<FullGameData>, String> {
    service::update_games_batch_data(
        &db,
        updates.into_iter().map(|(id, data)| (id.0, data)).collect(),
    )
    .await
}

/// 获取指定游戏的备份数量
#[tauri::command]
pub async fn get_savedata_count(
    db: State<'_, DatabaseConnection>,
    game_id: EntityId,
) -> Result<u64, String> {
    service::get_savedata_count_data(&db, game_id.0).await
}

/// 获取指定游戏的所有备份记录
#[tauri::command]
pub async fn get_savedata_records(
    db: State<'_, DatabaseConnection>,
    game_id: EntityId,
) -> Result<Vec<SavedataRecord>, String> {
    service::get_savedata_records_data(&db, game_id.0).await
}
