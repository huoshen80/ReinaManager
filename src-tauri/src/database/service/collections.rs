use super::require_games;
use crate::database::dto::{InsertCollectionData, UpdateCollectionData};
use crate::database::repository::{
    collections_repository::{
        CategoryWithCount, CollectionBackendSortField, CollectionsRepository, GroupWithCount,
    },
    games_repository::SortOrder,
};
use sea_orm::DatabaseConnection;
use uuid::Uuid;

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("合集名称不能为空".into());
    }
    Ok(())
}

pub(crate) async fn require_group(db: &DatabaseConnection, id: Uuid) -> Result<(), String> {
    let group = get_collection_data(db, id).await?.ok_or("分组不存在")?;
    if group.parent_id.is_some() {
        return Err("目标必须是根分组".into());
    }
    Ok(())
}

async fn require_categories(db: &DatabaseConnection, ids: &[Uuid]) -> Result<(), String> {
    let ids: std::collections::HashSet<_> = ids.iter().copied().collect();
    if !ids.is_empty()
        && CollectionsRepository::count_categories(db, &ids)
            .await
            .map_err(|e| format!("查询分类失败: {e}"))?
            != ids.len() as u64
    {
        return Err("分类不存在或目标为根分组".into());
    }
    Ok(())
}

fn validate_collection_sort(
    sort_field: Option<CollectionBackendSortField>,
    sort_order: Option<SortOrder>,
) -> Result<Option<(CollectionBackendSortField, SortOrder)>, String> {
    match (sort_field, sort_order) {
        (None, None) => Ok(None),
        (Some(sort_field), Some(sort_order)) => Ok(Some((sort_field, sort_order))),
        _ => Err("排序字段和排序方向必须同时提供".to_string()),
    }
}

pub(crate) async fn create_collection_data(
    db: &DatabaseConnection,
    name: String,
    parent_id: Option<Uuid>,
    sort_order: i32,
    icon: Option<String>,
) -> Result<crate::entity::collections::Model, String> {
    let data = InsertCollectionData {
        name,
        parent_id,
        sort_order,
        icon,
    }
    .cleaned();
    validate_name(&data.name)?;
    if let Some(parent) = data.parent_id {
        require_group(db, parent).await?;
    }

    CollectionsRepository::create(db, data)
        .await
        .map_err(|e| format!("创建合集失败: {}", e))
}

pub(crate) async fn find_root_collections_data(
    db: &DatabaseConnection,
) -> Result<Vec<crate::entity::collections::Model>, String> {
    CollectionsRepository::find_root_collections(db)
        .await
        .map_err(|e| format!("获取根合集失败: {}", e))
}

pub(crate) async fn get_root_collection_data(
    db: &DatabaseConnection,
    sort_field: Option<CollectionBackendSortField>,
    sort_order: Option<SortOrder>,
) -> Result<Vec<GroupWithCount>, String> {
    let sort = validate_collection_sort(sort_field, sort_order)?;
    CollectionsRepository::get_root_collections_with_count(db, sort)
        .await
        .map_err(|e| format!("获取根分组列表失败: {}", e))
}

pub(crate) async fn get_collection_data(
    db: &DatabaseConnection,
    id: Uuid,
) -> Result<Option<crate::entity::collections::Model>, String> {
    CollectionsRepository::find_by_id(db, id)
        .await
        .map_err(|e| format!("查询合集失败: {e}"))
}

pub(crate) async fn update_collection_data(
    db: &DatabaseConnection,
    id: Uuid,
    data: UpdateCollectionData,
) -> Result<crate::entity::collections::Model, String> {
    let data = data.cleaned();
    if let Some(name) = &data.name {
        validate_name(name)?;
    }
    if let Some(parent) = data.parent_id {
        // 不允许改变分组与分类的身份，否则已有子分类或游戏成员将失去有效归属。
        let parent = parent.ok_or("只允许分类在根分组之间移动")?;
        require_categories(db, &[id]).await?;
        require_group(db, parent).await?;
    }
    CollectionsRepository::update(db, id, data)
        .await
        .map_err(|e| format!("更新合集失败: {e}"))
}

pub(crate) async fn delete_collection_data(
    db: &DatabaseConnection,
    id: Uuid,
) -> Result<u64, String> {
    CollectionsRepository::delete(db, id)
        .await
        .map(|result| result.rows_affected)
        .map_err(|e| format!("删除合集失败: {}", e))
}

pub(crate) async fn remove_collection_game_data(
    db: &DatabaseConnection,
    game_ids: Vec<Uuid>,
    collection_id: Uuid,
) -> Result<u64, String> {
    require_categories(db, &[collection_id]).await?;
    require_games(db, &game_ids).await?;
    CollectionsRepository::remove_games_from_collection(db, game_ids, collection_id)
        .await
        .map(|result| result.rows_affected)
        .map_err(|e| format!("从合集中批量移除游戏失败: {}", e))
}

pub(crate) async fn get_collection_game_data(
    db: &DatabaseConnection,
    collection_id: Uuid,
) -> Result<Vec<Uuid>, String> {
    require_categories(db, &[collection_id]).await?;
    CollectionsRepository::get_games_in_collection(db, collection_id)
        .await
        .map_err(|e| format!("获取合集中的游戏失败: {}", e))
}

pub(crate) async fn get_game_collection_ids_data(
    db: &DatabaseConnection,
    game_id: Uuid,
) -> Result<Vec<Uuid>, String> {
    require_games(db, &[game_id]).await?;
    CollectionsRepository::get_game_collection_ids(db, game_id)
        .await
        .map_err(|e| format!("获取游戏所在合集失败: {}", e))
}

pub(crate) async fn add_collection_game_data(
    db: &DatabaseConnection,
    game_ids: Vec<Uuid>,
    collection_ids: Vec<Uuid>,
) -> Result<(), String> {
    require_categories(db, &collection_ids).await?;
    require_games(db, &game_ids).await?;
    CollectionsRepository::add_games_to_collections(db, game_ids, collection_ids)
        .await
        .map_err(|e| format!("批量添加游戏到合集失败: {}", e))
}

pub(crate) async fn set_game_collections_data(
    db: &DatabaseConnection,
    game_id: Uuid,
    collection_ids: Vec<Uuid>,
) -> Result<(), String> {
    require_categories(db, &collection_ids).await?;
    require_games(db, &[game_id]).await?;
    CollectionsRepository::set_game_collections(db, game_id, collection_ids)
        .await
        .map_err(|e| format!("设置游戏合集失败: {}", e))
}

pub(crate) async fn update_category_games_data(
    db: &DatabaseConnection,
    game_ids: Vec<Uuid>,
    collection_id: Uuid,
) -> Result<(), String> {
    require_categories(db, &[collection_id]).await?;
    require_games(db, &game_ids).await?;
    CollectionsRepository::update_category_games(db, game_ids, collection_id)
        .await
        .map_err(|e| format!("批量更新分类游戏失败: {}", e))
}

pub(crate) async fn reorder_category_games_data(
    db: &DatabaseConnection,
    ordered_game_ids: Vec<Uuid>,
    collection_id: Uuid,
) -> Result<(), String> {
    CollectionsRepository::reorder_category_games(db, ordered_game_ids, collection_id)
        .await
        .map_err(|e| format!("调整分类游戏顺序失败: {}", e))
}

pub(crate) async fn count_games_in_group_data(
    db: &DatabaseConnection,
    group_id: Uuid,
) -> Result<u64, String> {
    require_group(db, group_id).await?;
    CollectionsRepository::count_games_in_group(db, group_id)
        .await
        .map_err(|e| format!("获取分组游戏数量失败: {}", e))
}

pub(crate) async fn get_category_data(
    db: &DatabaseConnection,
    group_id: Uuid,
    sort_field: Option<CollectionBackendSortField>,
    sort_order: Option<SortOrder>,
) -> Result<Vec<CategoryWithCount>, String> {
    let sort = validate_collection_sort(sort_field, sort_order)?;
    require_group(db, group_id).await?;
    CollectionsRepository::get_categories_with_count(db, group_id, sort)
        .await
        .map_err(|e| format!("获取分类列表失败: {}", e))
}
