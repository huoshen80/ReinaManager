use crate::database::dto::UpdateCollectionData;
use crate::database::repository::{
    collections_repository::{CategoryWithCount, CollectionBackendSortField, GroupWithCount},
    games_repository::SortOrder,
};
use crate::database::service;
use crate::entity::identity::EntityId;
use sea_orm::DatabaseConnection;
use tauri::State;
use uuid::Uuid;

/// 创建合集
#[tauri::command]
pub async fn create_collection(
    db: State<'_, DatabaseConnection>,
    name: String,
    parent_id: Option<EntityId>,
    sort_order: i32,
    icon: Option<String>,
) -> Result<crate::entity::collections::Model, String> {
    service::create_collection_data(&db, name, parent_id.map(|id| id.0), sort_order, icon).await
}

/// 获取根合集
#[tauri::command]
pub async fn find_root_collections(
    db: State<'_, DatabaseConnection>,
) -> Result<Vec<crate::entity::collections::Model>, String> {
    service::find_root_collections_data(&db).await
}

/// 获取根分组列表（带游戏数量）
#[tauri::command]
pub async fn get_root_collections_with_count(
    db: State<'_, DatabaseConnection>,
    sort_field: Option<CollectionBackendSortField>,
    sort_order: Option<SortOrder>,
) -> Result<Vec<GroupWithCount>, String> {
    service::get_root_collection_data(&db, sort_field, sort_order).await
}

#[tauri::command]
pub async fn get_collection(
    db: State<'_, DatabaseConnection>,
    id: EntityId,
) -> Result<Option<crate::entity::collections::Model>, String> {
    service::get_collection_data(&db, id.0).await
}

/// 更新合集
#[tauri::command]
pub async fn update_collection(
    db: State<'_, DatabaseConnection>,
    id: EntityId,
    name: Option<String>,
    parent_id: Option<Option<EntityId>>,
    sort_order: Option<i32>,
    icon: Option<Option<String>>,
) -> Result<crate::entity::collections::Model, String> {
    service::update_collection_data(
        &db,
        id.0,
        UpdateCollectionData {
            name,
            parent_id: parent_id.map(|parent| parent.map(|id| id.0)),
            sort_order,
            icon,
        },
    )
    .await
}

/// 删除合集
#[tauri::command]
pub async fn delete_collection(
    db: State<'_, DatabaseConnection>,
    id: EntityId,
) -> Result<u64, String> {
    service::delete_collection_data(&db, id.0).await
}

/// 从单个合集中批量移除游戏
#[tauri::command]
pub async fn remove_games_from_collection(
    db: State<'_, DatabaseConnection>,
    game_ids: Vec<EntityId>,
    collection_id: EntityId,
) -> Result<u64, String> {
    service::remove_collection_game_data(
        &db,
        game_ids.into_iter().map(|id| id.0).collect(),
        collection_id.0,
    )
    .await
}

/// 获取合集中的所有游戏 ID
#[tauri::command]
pub async fn get_games_in_collection(
    db: State<'_, DatabaseConnection>,
    collection_id: EntityId,
) -> Result<Vec<Uuid>, String> {
    service::get_collection_game_data(&db, collection_id.0).await
}

/// 获取游戏所在的所有合集 ID
#[tauri::command]
pub async fn get_game_collection_ids(
    db: State<'_, DatabaseConnection>,
    game_id: EntityId,
) -> Result<Vec<Uuid>, String> {
    service::get_game_collection_ids_data(&db, game_id.0).await
}

/// 批量将多个游戏添加到多个合集
#[tauri::command]
pub async fn add_games_to_collections(
    db: State<'_, DatabaseConnection>,
    game_ids: Vec<EntityId>,
    collection_ids: Vec<EntityId>,
) -> Result<(), String> {
    service::add_collection_game_data(
        &db,
        game_ids.into_iter().map(|id| id.0).collect(),
        collection_ids.into_iter().map(|id| id.0).collect(),
    )
    .await
}

/// 设置单个游戏所在的合集列表
#[tauri::command]
pub async fn set_game_collections(
    db: State<'_, DatabaseConnection>,
    game_id: EntityId,
    collection_ids: Vec<EntityId>,
) -> Result<(), String> {
    service::set_game_collections_data(
        &db,
        game_id.0,
        collection_ids.into_iter().map(|id| id.0).collect(),
    )
    .await
}

/// 批量更新分类中的游戏列表
#[tauri::command]
pub async fn update_category_games(
    db: State<'_, DatabaseConnection>,
    game_ids: Vec<EntityId>,
    collection_id: EntityId,
) -> Result<(), String> {
    service::update_category_games_data(
        &db,
        game_ids.into_iter().map(|id| id.0).collect(),
        collection_id.0,
    )
    .await
}

/// 仅调整分类内的游戏顺序，不增删成员。
#[tauri::command]
pub async fn reorder_category_games(
    db: State<'_, DatabaseConnection>,
    ordered_game_ids: Vec<EntityId>,
    collection_id: EntityId,
) -> Result<(), String> {
    service::reorder_category_games_data(
        &db,
        ordered_game_ids.into_iter().map(|id| id.0).collect(),
        collection_id.0,
    )
    .await
}

/// 获取分组中的游戏总数
#[tauri::command]
pub async fn count_games_in_group(
    db: State<'_, DatabaseConnection>,
    group_id: EntityId,
) -> Result<u64, String> {
    service::count_games_in_group_data(&db, group_id.0).await
}

/// 获取指定分组的分类列表（带游戏数量）
#[tauri::command]
pub async fn get_categories_with_count(
    db: State<'_, DatabaseConnection>,
    group_id: EntityId,
    sort_field: Option<CollectionBackendSortField>,
    sort_order: Option<SortOrder>,
) -> Result<Vec<CategoryWithCount>, String> {
    service::get_category_data(&db, group_id.0, sort_field, sort_order).await
}
