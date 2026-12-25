use crate::database::dto::{InsertCollectionData, UpdateCollectionData};
use crate::database::repository::games_repository::SortOrder;
use crate::entity::prelude::*;
use crate::entity::{collections, game_collection_link};
use sea_orm::prelude::TextUuid;
use sea_orm::{sea_query::Expr, *};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use uuid::Uuid;

/// 合集数据仓库
pub struct CollectionsRepository;

/// 带游戏数量的分类
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryWithCount {
    pub id: Uuid,
    pub name: String,
    pub icon: Option<String>,
    pub sort_order: i32,
    pub game_count: u64,
    pub created_at: Option<i32>,
    pub updated_at: Option<i32>,
}

/// 带游戏数量的根分组
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupWithCount {
    pub id: Uuid,
    pub name: String,
    pub icon: Option<String>,
    pub sort_order: i32,
    pub game_count: u64,
    pub created_at: Option<i32>,
    pub updated_at: Option<i32>,
}

/// 由后端负责的合集排序字段
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionBackendSortField {
    CreatedAt,
    UpdatedAt,
    GameCount,
}

#[derive(Debug, Clone, Copy)]
struct CollectionSortValues {
    id: Uuid,
    created_at: Option<i32>,
    updated_at: Option<i32>,
    game_count: u64,
}

fn apply_sort_order(ordering: Ordering, sort_order: SortOrder) -> Ordering {
    match sort_order {
        SortOrder::Asc => ordering,
        SortOrder::Desc => ordering.reverse(),
    }
}

fn compare_optional_time(left: Option<i32>, right: Option<i32>, sort_order: SortOrder) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => apply_sort_order(left.cmp(&right), sort_order),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn sort_collection_results<T>(
    values: &mut [T],
    sort_field: CollectionBackendSortField,
    sort_order: SortOrder,
    get_values: impl Fn(&T) -> CollectionSortValues,
) {
    values.sort_by(|left, right| {
        let left = get_values(left);
        let right = get_values(right);
        let field_ordering = match sort_field {
            CollectionBackendSortField::CreatedAt => {
                compare_optional_time(left.created_at, right.created_at, sort_order)
            }
            CollectionBackendSortField::UpdatedAt => {
                compare_optional_time(left.updated_at, right.updated_at, sort_order)
            }
            CollectionBackendSortField::GameCount => {
                apply_sort_order(left.game_count.cmp(&right.game_count), sort_order)
            }
        };

        field_ordering.then_with(|| left.id.cmp(&right.id))
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GameCollectionPair {
    game_id: Uuid,
    collection_id: Uuid,
}

struct GameCollectionInsert {
    game_id: Uuid,
    collection_id: Uuid,
    sort_order: i32,
}

struct GameCollectionDiff {
    to_insert: Vec<GameCollectionPair>,
    to_delete: Vec<GameCollectionPair>,
}

struct CategoryGamesDiff {
    to_delete: Vec<GameCollectionPair>,
    to_insert: Vec<GameCollectionInsert>,
    to_update_sort_orders: Vec<(GameCollectionPair, i32)>,
}

impl CollectionsRepository {
    fn unique_ids(ids: Vec<Uuid>) -> Vec<Uuid> {
        let mut seen = std::collections::HashSet::new();
        ids.into_iter().filter(|id| seen.insert(*id)).collect()
    }

    fn diff_game_collection_pairs(
        current_links: &[game_collection_link::Model],
        target_pairs: &[GameCollectionPair],
    ) -> GameCollectionDiff {
        use std::collections::HashSet;

        let current_pairs = current_links
            .iter()
            .map(|link| GameCollectionPair {
                game_id: link.game_id.0,
                collection_id: link.collection_id.0,
            })
            .collect::<HashSet<_>>();
        let target_pair_set = target_pairs.iter().copied().collect::<HashSet<_>>();

        let to_insert = target_pairs
            .iter()
            .filter(|pair| !current_pairs.contains(pair))
            .copied()
            .collect();
        let to_delete = current_pairs
            .difference(&target_pair_set)
            .copied()
            .collect();

        GameCollectionDiff {
            to_insert,
            to_delete,
        }
    }

    fn build_category_games_diff(
        current_links: &[game_collection_link::Model],
        new_game_ids: Vec<Uuid>,
        collection_id: Uuid,
    ) -> CategoryGamesDiff {
        use std::collections::{HashMap, HashSet};

        let new_game_ids = Self::unique_ids(new_game_ids);
        let mut current_map = current_links
            .iter()
            .map(|link| (link.game_id.0, link.sort_order))
            .collect::<HashMap<_, _>>();
        let new_set = new_game_ids.iter().copied().collect::<HashSet<_>>();

        let to_delete = current_links
            .iter()
            .filter(|link| !new_set.contains(&link.game_id.0))
            .map(|link| GameCollectionPair {
                game_id: link.game_id.0,
                collection_id: link.collection_id.0,
            })
            .collect();
        let mut to_insert = Vec::new();
        let mut to_update_sort_orders = Vec::new();

        for (new_order, game_id) in new_game_ids.into_iter().enumerate() {
            let new_order = new_order as i32;
            if let Some(old_order) = current_map.remove(&game_id) {
                if old_order != new_order {
                    to_update_sort_orders.push((
                        GameCollectionPair {
                            game_id,
                            collection_id,
                        },
                        new_order,
                    ));
                }
            } else {
                to_insert.push(GameCollectionInsert {
                    game_id,
                    collection_id,
                    sort_order: new_order,
                });
            }
        }

        CategoryGamesDiff {
            to_delete,
            to_insert,
            to_update_sort_orders,
        }
    }

    async fn delete_game_collection_links(
        txn: &DatabaseTransaction,
        pairs: Vec<GameCollectionPair>,
    ) -> Result<(), DbErr> {
        if pairs.is_empty() {
            return Ok(());
        }

        for pair in pairs {
            GameCollectionLink::delete_by_id((
                TextUuid(pair.game_id),
                TextUuid(pair.collection_id),
            ))
            .exec(txn)
            .await?;
        }
        Ok(())
    }

    async fn insert_game_collection_links(
        txn: &DatabaseTransaction,
        inserts: Vec<GameCollectionInsert>,
    ) -> Result<(), DbErr> {
        if inserts.is_empty() {
            return Ok(());
        }

        let now = chrono::Utc::now().timestamp() as i32;
        let models = inserts
            .into_iter()
            .map(|insert| game_collection_link::ActiveModel {
                game_id: Set(insert.game_id.into()),
                collection_id: Set(insert.collection_id.into()),
                sort_order: Set(insert.sort_order),
                created_at: Set(Some(now)),
            })
            .collect::<Vec<_>>();

        GameCollectionLink::insert_many(models).exec(txn).await?;
        Ok(())
    }

    async fn update_game_collection_sort_orders(
        txn: &DatabaseTransaction,
        updates: Vec<(GameCollectionPair, i32)>,
    ) -> Result<(), DbErr> {
        if updates.is_empty() {
            return Ok(());
        }

        for (pair, order) in updates {
            GameCollectionLink::update_many()
                .col_expr(game_collection_link::Column::SortOrder, Expr::value(order))
                .filter(game_collection_link::Column::GameId.eq(TextUuid(pair.game_id)))
                .filter(game_collection_link::Column::CollectionId.eq(TextUuid(pair.collection_id)))
                .exec(txn)
                .await?;
        }
        Ok(())
    }

    async fn build_append_inserts(
        txn: &DatabaseTransaction,
        pairs: Vec<GameCollectionPair>,
    ) -> Result<Vec<GameCollectionInsert>, DbErr> {
        use std::collections::{HashMap, HashSet};

        let collection_ids = pairs
            .iter()
            .map(|pair| pair.collection_id)
            .collect::<HashSet<_>>();
        let mut next_orders = HashMap::new();

        for collection_id in collection_ids {
            let next_order = GameCollectionLink::find()
                .filter(game_collection_link::Column::CollectionId.eq(TextUuid(collection_id)))
                .order_by_desc(game_collection_link::Column::SortOrder)
                .one(txn)
                .await?
                .map(|link| link.sort_order + 1)
                .unwrap_or(0);
            next_orders.insert(collection_id, next_order);
        }

        let inserts = pairs
            .into_iter()
            .map(|pair| {
                let sort_order = next_orders.entry(pair.collection_id).or_insert(0);
                let insert = GameCollectionInsert {
                    game_id: pair.game_id,
                    collection_id: pair.collection_id,
                    sort_order: *sort_order,
                };
                *sort_order += 1;
                insert
            })
            .collect();

        Ok(inserts)
    }

    // ==================== 合集 CRUD 操作 ====================

    /// 创建合集
    pub async fn create(
        db: &DatabaseConnection,
        data: InsertCollectionData,
    ) -> Result<collections::Model, DbErr> {
        let now = chrono::Utc::now().timestamp() as i32;

        let collection = collections::ActiveModel {
            id: Set(Uuid::now_v7().into()),
            name: Set(data.name),
            parent_id: Set(data.parent_id.map(collections::ParentId)),
            sort_order: Set(data.sort_order),
            icon: Set(data.icon),
            created_at: Set(Some(now)),
            updated_at: Set(Some(now)),
        };

        collection.insert(db).await
    }

    pub async fn find_by_id(
        db: &DatabaseConnection,
        id: Uuid,
    ) -> Result<Option<collections::Model>, DbErr> {
        Collections::find_by_id(id).one(db).await
    }

    pub(crate) async fn count_categories(
        db: &DatabaseConnection,
        ids: &std::collections::HashSet<Uuid>,
    ) -> Result<u64, DbErr> {
        Collections::find()
            .filter(collections::Column::Id.is_in(ids.iter().copied().map(TextUuid)))
            .filter(collections::Column::ParentId.is_not_null())
            .count(db)
            .await
    }

    /// 获取根合集（parent_id 为 NULL）
    pub async fn find_root_collections(
        db: &DatabaseConnection,
    ) -> Result<Vec<collections::Model>, DbErr> {
        Collections::find()
            .filter(collections::Column::ParentId.is_null())
            .order_by_asc(collections::Column::SortOrder)
            .all(db)
            .await
    }

    /// 获取子合集
    pub async fn find_children(
        db: &DatabaseConnection,
        parent_id: Uuid,
    ) -> Result<Vec<collections::Model>, DbErr> {
        Collections::find()
            .filter(collections::Column::ParentId.eq(TextUuid(parent_id)))
            .order_by_asc(collections::Column::SortOrder)
            .all(db)
            .await
    }

    /// 更新合集
    pub async fn update(
        db: &DatabaseConnection,
        id: Uuid,
        data: UpdateCollectionData,
    ) -> Result<collections::Model, DbErr> {
        let existing = Collections::find_by_id(id)
            .one(db)
            .await?
            .ok_or(DbErr::RecordNotFound("Collection not found".to_string()))?;

        let mut active: collections::ActiveModel = existing.into();

        if let Some(n) = data.name {
            active.name = Set(n);
        }
        if let Some(p) = data.parent_id {
            active.parent_id = Set(p.map(collections::ParentId));
        }
        if let Some(s) = data.sort_order {
            active.sort_order = Set(s);
        }
        if let Some(i) = data.icon {
            active.icon = Set(i);
        }

        active.updated_at = Set(Some(chrono::Utc::now().timestamp() as i32));

        active.update(db).await
    }

    /// 删除合集（会级联删除子合集和游戏关联）
    pub async fn delete(db: &DatabaseConnection, id: Uuid) -> Result<DeleteResult, DbErr> {
        Collections::delete_by_id(id).exec(db).await
    }

    // ==================== 游戏-合集关联操作 ====================

    /// 从单个合集中批量移除游戏
    pub async fn remove_games_from_collection(
        db: &DatabaseConnection,
        game_ids: Vec<Uuid>,
        collection_id: Uuid,
    ) -> Result<DeleteResult, DbErr> {
        let game_ids = Self::unique_ids(game_ids);
        if game_ids.is_empty() {
            return Ok(DeleteResult::empty());
        }

        GameCollectionLink::delete_many()
            .filter(game_collection_link::Column::CollectionId.eq(TextUuid(collection_id)))
            .filter(game_collection_link::Column::GameId.is_in(game_ids.into_iter().map(TextUuid)))
            .exec(db)
            .await
    }

    /// 获取合集中的所有游戏 ID
    pub async fn get_games_in_collection(
        db: &DatabaseConnection,
        collection_id: Uuid,
    ) -> Result<Vec<Uuid>, DbErr> {
        let links = GameCollectionLink::find()
            .filter(game_collection_link::Column::CollectionId.eq(TextUuid(collection_id)))
            .order_by_asc(game_collection_link::Column::SortOrder)
            .all(db)
            .await?;

        Ok(links.into_iter().map(|link| link.game_id.0).collect())
    }

    /// 获取游戏所在的所有合集 ID
    pub async fn get_game_collection_ids(
        db: &DatabaseConnection,
        game_id: Uuid,
    ) -> Result<Vec<Uuid>, DbErr> {
        let links = GameCollectionLink::find()
            .filter(game_collection_link::Column::GameId.eq(TextUuid(game_id)))
            .order_by_asc(game_collection_link::Column::CollectionId)
            .all(db)
            .await?;

        Ok(links.into_iter().map(|link| link.collection_id.0).collect())
    }

    /// 批量将多个游戏添加到多个合集，已存在的关联会跳过
    pub async fn add_games_to_collections(
        db: &DatabaseConnection,
        game_ids: Vec<Uuid>,
        collection_ids: Vec<Uuid>,
    ) -> Result<(), DbErr> {
        let game_ids = Self::unique_ids(game_ids);
        let collection_ids = Self::unique_ids(collection_ids);
        if game_ids.is_empty() || collection_ids.is_empty() {
            return Ok(());
        }

        let txn = db.begin().await?;
        let current_links = GameCollectionLink::find()
            .filter(
                game_collection_link::Column::GameId.is_in(game_ids.iter().copied().map(TextUuid)),
            )
            .filter(
                game_collection_link::Column::CollectionId
                    .is_in(collection_ids.iter().copied().map(TextUuid)),
            )
            .all(&txn)
            .await?;
        let target_pairs = collection_ids
            .iter()
            .flat_map(|collection_id| {
                game_ids.iter().map(|game_id| GameCollectionPair {
                    game_id: *game_id,
                    collection_id: *collection_id,
                })
            })
            .collect::<Vec<_>>();
        let diff = Self::diff_game_collection_pairs(&current_links, &target_pairs);
        let inserts = Self::build_append_inserts(&txn, diff.to_insert).await?;
        Self::insert_game_collection_links(&txn, inserts).await?;

        txn.commit().await?;
        Ok(())
    }

    /// 设置单个游戏所在的合集列表
    pub async fn set_game_collections(
        db: &DatabaseConnection,
        game_id: Uuid,
        collection_ids: Vec<Uuid>,
    ) -> Result<(), DbErr> {
        let txn = db.begin().await?;

        let current_links = GameCollectionLink::find()
            .filter(game_collection_link::Column::GameId.eq(TextUuid(game_id)))
            .all(&txn)
            .await?;
        let target_pairs = Self::unique_ids(collection_ids)
            .into_iter()
            .map(|collection_id| GameCollectionPair {
                game_id,
                collection_id,
            })
            .collect::<Vec<_>>();
        let diff = Self::diff_game_collection_pairs(&current_links, &target_pairs);
        Self::delete_game_collection_links(&txn, diff.to_delete).await?;
        let inserts = Self::build_append_inserts(&txn, diff.to_insert).await?;
        Self::insert_game_collection_links(&txn, inserts).await?;

        txn.commit().await?;
        Ok(())
    }

    /// 批量更新分类中的游戏列表（差异计算优化版）
    /// 将分类中的游戏完全替换为 game_ids
    ///
    /// 算法策略：
    /// 1. 查询现有游戏列表
    /// 2. 计算差异：找出需要删除、新增、更新排序的游戏
    /// 3. 只执行必要的数据库操作
    ///
    /// 优势：
    /// - 减少数据库 I/O 操作
    /// - 保留未变动游戏的主键 ID
    /// - 适合局部修改的场景
    pub async fn update_category_games(
        db: &DatabaseConnection,
        new_game_ids: Vec<Uuid>,
        collection_id: Uuid,
    ) -> Result<(), DbErr> {
        let txn = db.begin().await?;
        let current_links = GameCollectionLink::find()
            .filter(game_collection_link::Column::CollectionId.eq(TextUuid(collection_id)))
            .all(&txn)
            .await?;
        let diff = Self::build_category_games_diff(&current_links, new_game_ids, collection_id);

        Self::delete_game_collection_links(&txn, diff.to_delete).await?;
        Self::insert_game_collection_links(&txn, diff.to_insert).await?;
        Self::update_game_collection_sort_orders(&txn, diff.to_update_sort_orders).await?;
        txn.commit().await?;

        Ok(())
    }

    /// 调整分类中的游戏顺序，成员集合必须与当前数据库完全一致。
    pub async fn reorder_category_games(
        db: &DatabaseConnection,
        ordered_game_ids: Vec<Uuid>,
        collection_id: Uuid,
    ) -> Result<(), DbErr> {
        let txn = db.begin().await?;
        let category = Collections::find_by_id(collection_id)
            .one(&txn)
            .await?
            .ok_or_else(|| DbErr::RecordNotFound("分类不存在".to_string()))?;
        if category.parent_id.is_none() {
            return Err(DbErr::Custom("只能调整分类中的游戏顺序".to_string()));
        }

        let current_links = GameCollectionLink::find()
            .filter(game_collection_link::Column::CollectionId.eq(TextUuid(collection_id)))
            .all(&txn)
            .await?;
        if ordered_game_ids.len() != current_links.len() {
            return Err(DbErr::Custom("分类成员已变化，请刷新后重试".to_string()));
        }

        let mut remaining = current_links
            .into_iter()
            .map(|link| (link.game_id.0, link.sort_order))
            .collect::<std::collections::HashMap<_, _>>();
        let mut updates = Vec::new();
        for (order, game_id) in ordered_game_ids.into_iter().enumerate() {
            // 移除后再查找会拒绝重复 ID；所有校验完成前不执行任何写入。
            let old_order = remaining.remove(&game_id).ok_or_else(|| {
                DbErr::Custom("排序列表包含重复或不属于当前分类的游戏".to_string())
            })?;
            let order = i32::try_from(order)
                .map_err(|_| DbErr::Custom("分类中的游戏数量超出排序范围".to_string()))?;
            if old_order != order {
                updates.push((
                    GameCollectionPair {
                        game_id,
                        collection_id,
                    },
                    order,
                ));
            }
        }

        Self::update_game_collection_sort_orders(&txn, updates).await?;
        txn.commit().await?;
        Ok(())
    }

    // ==================== 前端友好的组合 API ====================

    /// 获取根分组列表（带游戏数量）
    pub async fn get_root_collections_with_count(
        db: &DatabaseConnection,
        sort: Option<(CollectionBackendSortField, SortOrder)>,
    ) -> Result<Vec<GroupWithCount>, DbErr> {
        let groups = Self::find_root_collections(db).await?;
        let group_ids = groups.iter().map(|group| group.id.0).collect::<Vec<_>>();
        let counts = Self::batch_count_games_in_groups(db, group_ids).await?;
        let mut groups = groups
            .into_iter()
            .map(|group| GroupWithCount {
                id: group.id.0,
                name: group.name,
                icon: group.icon,
                sort_order: group.sort_order,
                game_count: counts.get(&group.id.0).copied().unwrap_or(0),
                created_at: group.created_at,
                updated_at: group.updated_at,
            })
            .collect::<Vec<_>>();

        if let Some((sort_field, sort_order)) = sort {
            sort_collection_results(&mut groups, sort_field, sort_order, |group| {
                CollectionSortValues {
                    id: group.id,
                    created_at: group.created_at,
                    updated_at: group.updated_at,
                    game_count: group.game_count,
                }
            });
        }

        Ok(groups)
    }

    /// 批量获取多个分组的游戏数量
    ///
    /// 返回 HashMap<group_id, game_count>
    pub async fn batch_count_games_in_groups(
        db: &DatabaseConnection,
        group_ids: Vec<Uuid>,
    ) -> Result<std::collections::HashMap<Uuid, u64>, DbErr> {
        use std::collections::HashMap;

        if group_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let mut result = group_ids
            .iter()
            .copied()
            .map(|group_id| (group_id, 0))
            .collect::<HashMap<_, _>>();

        let counts = Collections::find()
            .filter(collections::Column::ParentId.is_in(group_ids.iter().copied().map(TextUuid)))
            .join(
                JoinType::InnerJoin,
                collections::Relation::GameCollectionLink.def(),
            )
            .select_only()
            .column(collections::Column::ParentId)
            .column_as(
                Expr::col(game_collection_link::Column::GameId).count_distinct(),
                "game_count",
            )
            .group_by(collections::Column::ParentId)
            .into_tuple::<(TextUuid, i64)>()
            .all(db)
            .await?;

        for (group_id, count) in counts {
            result.insert(group_id.0, count as u64);
        }

        Ok(result)
    }

    /// 获取单个分组中的游戏总数（统计该分组下所有分类的游戏数）
    ///
    /// 注意：如果需要获取多个分组的游戏数，请使用 batch_count_games_in_groups
    pub async fn count_games_in_group(
        db: &DatabaseConnection,
        group_id: Uuid,
    ) -> Result<u64, DbErr> {
        Self::group_members(group_id).count(db).await
    }

    fn group_members(group_id: Uuid) -> Select<GameCollectionLink> {
        GameCollectionLink::find()
            .filter(
                game_collection_link::Column::CollectionId.in_subquery(
                    Collections::find()
                        .select_only()
                        .column(collections::Column::Id)
                        .filter(collections::Column::ParentId.eq(TextUuid(group_id)))
                        .into_query(),
                ),
            )
            .select_only()
            .column(game_collection_link::Column::GameId)
            .distinct()
    }

    pub(crate) async fn group_game_ids(
        db: &DatabaseConnection,
        group_id: Uuid,
    ) -> Result<std::collections::HashSet<Uuid>, DbErr> {
        Self::group_members(group_id)
            .into_tuple::<TextUuid>()
            .all(db)
            .await
            .map(|ids| ids.into_iter().map(|id| id.0).collect())
    }

    /// 获取指定分组的分类列表（带游戏数量）
    pub async fn get_categories_with_count(
        db: &DatabaseConnection,
        group_id: Uuid,
        sort: Option<(CollectionBackendSortField, SortOrder)>,
    ) -> Result<Vec<CategoryWithCount>, DbErr> {
        use std::collections::HashMap;

        let categories = Self::find_children(db, group_id).await?;
        if categories.is_empty() {
            return Ok(Vec::new());
        }

        let category_ids = categories
            .iter()
            .map(|category| category.id.0)
            .collect::<Vec<_>>();
        let counts = GameCollectionLink::find()
            .filter(
                game_collection_link::Column::CollectionId
                    .is_in(category_ids.into_iter().map(TextUuid)),
            )
            .select_only()
            .column(game_collection_link::Column::CollectionId)
            .column_as(game_collection_link::Column::GameId.count(), "game_count")
            .group_by(game_collection_link::Column::CollectionId)
            .into_tuple::<(TextUuid, i64)>()
            .all(db)
            .await?
            .into_iter()
            .map(|(collection_id, count)| (collection_id.0, count as u64))
            .collect::<HashMap<_, _>>();

        let mut categories = categories
            .into_iter()
            .map(|category| CategoryWithCount {
                id: category.id.0,
                name: category.name,
                icon: category.icon,
                sort_order: category.sort_order,
                game_count: counts.get(&category.id.0).copied().unwrap_or(0),
                created_at: category.created_at,
                updated_at: category.updated_at,
            })
            .collect::<Vec<_>>();

        if let Some((sort_field, sort_order)) = sort {
            sort_collection_results(&mut categories, sort_field, sort_order, |category| {
                CollectionSortValues {
                    id: category.id,
                    created_at: category.created_at,
                    updated_at: category.updated_at,
                    game_count: category.game_count,
                }
            });
        }

        Ok(categories)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repository::game_stats_repository::tests::id;

    async fn setup_database() -> DatabaseConnection {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        db.execute_unprepared(
            r#"
            PRAGMA foreign_keys = ON;
            CREATE TABLE games (id TEXT PRIMARY KEY);
            CREATE TABLE collections (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                parent_id TEXT REFERENCES collections(id),
                sort_order INTEGER NOT NULL DEFAULT 0,
                icon TEXT,
                created_at INTEGER,
                updated_at INTEGER
            );
            CREATE TABLE game_collection_link (
                game_id TEXT NOT NULL REFERENCES games(id),
                collection_id TEXT NOT NULL REFERENCES collections(id),
                sort_order INTEGER NOT NULL,
                created_at INTEGER,
                PRIMARY KEY(game_id, collection_id)
            );
            "#,
        )
        .await
        .unwrap();
        for n in 1..=4 {
            db.execute_unprepared(&format!("INSERT INTO games VALUES ('{}')", id(n)))
                .await
                .unwrap();
        }
        db.execute_unprepared(&format!("
            INSERT INTO collections (id,name,parent_id) VALUES ('{root}','分组',NULL),('{category}','分类','{root}'),('{other}','其他分类','{root}'),('{empty}','空分类','{root}');
            INSERT INTO game_collection_link VALUES ('{one}','{category}',0,1000),('{two}','{category}',1,1001),('{three}','{category}',2,1002),('{four}','{other}',0,1003);
            ",root=id(1),category=id(10),other=id(20),empty=id(30),one=id(1),two=id(2),three=id(3),four=id(4)))

        .await
        .unwrap();
        db
    }

    async fn all_links(db: &DatabaseConnection) -> Vec<game_collection_link::Model> {
        GameCollectionLink::find()
            .order_by_asc(game_collection_link::Column::GameId)
            .all(db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn uuid_collection_lists_keep_groups_categories_and_distinct_counts() {
        let db = setup_database().await;
        db.execute_unprepared(&format!(
            "INSERT INTO collections (id,name,parent_id) VALUES ('{}','空分组',NULL); INSERT INTO game_collection_link VALUES ('{}','{}',1,1004)",
            id(40), id(1), id(20),
        )).await.unwrap();
        let groups = CollectionsRepository::get_root_collections_with_count(&db, None)
            .await
            .unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups
                .iter()
                .find(|group| group.id == id(1))
                .unwrap()
                .game_count,
            4
        );
        assert_eq!(
            groups
                .iter()
                .find(|group| group.id == id(40))
                .unwrap()
                .game_count,
            0
        );
        let categories = CollectionsRepository::get_categories_with_count(&db, id(1), None)
            .await
            .unwrap();
        assert_eq!(categories.len(), 3);
        for (category_id, expected_count) in [(id(10), 3), (id(20), 2), (id(30), 0)] {
            assert_eq!(
                categories
                    .iter()
                    .find(|category| category.id == category_id)
                    .unwrap()
                    .game_count,
                expected_count
            );
        }
        assert_eq!(
            CollectionsRepository::count_games_in_group(&db, id(1))
                .await
                .unwrap(),
            4
        );
    }

    #[tokio::test]
    async fn root_and_child_collection_writes_round_trip_nullable_uuid_parent() {
        let db = setup_database().await;
        let root = CollectionsRepository::create(
            &db,
            InsertCollectionData {
                name: "新分组".into(),
                parent_id: None,
                sort_order: 5,
                icon: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(root.parent_id, None);
        assert_eq!(
            serde_json::to_value(&root).unwrap()["parent_id"],
            serde_json::Value::Null
        );
        let child = CollectionsRepository::create(
            &db,
            InsertCollectionData {
                name: "新分类".into(),
                parent_id: Some(root.id.0),
                sort_order: 2,
                icon: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(child.parent_id.map(|id| id.0), Some(root.id.0));
        assert_eq!(
            serde_json::to_value(&child).unwrap()["parent_id"],
            root.id.to_string()
        );
        let root = CollectionsRepository::update(
            &db,
            root.id.0,
            UpdateCollectionData {
                name: Some("改名分组".into()),
                parent_id: None,
                sort_order: None,
                icon: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(root.name, "改名分组");
        assert_eq!(root.parent_id, None);
        let child = CollectionsRepository::update(
            &db,
            child.id.0,
            UpdateCollectionData {
                name: Some("改名分类".into()),
                parent_id: None,
                sort_order: None,
                icon: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            CollectionsRepository::find_children(&db, root.id.0)
                .await
                .unwrap(),
            vec![child.clone()]
        );
        let detached = CollectionsRepository::update(
            &db,
            child.id.0,
            UpdateCollectionData {
                name: None,
                parent_id: Some(None),
                sort_order: None,
                icon: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(detached.parent_id, None);
        assert!(
            CollectionsRepository::find_root_collections(&db)
                .await
                .unwrap()
                .iter()
                .any(|item| item.id == child.id)
        );
        let attached = CollectionsRepository::update(
            &db,
            child.id.0,
            UpdateCollectionData {
                name: None,
                parent_id: Some(Some(root.id.0)),
                sort_order: None,
                icon: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(attached.parent_id.map(|id| id.0), Some(root.id.0));
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "SELECT typeof(parent_id) AS storage FROM collections WHERE id = ?",
                [child.id.to_string().into()],
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.try_get::<String>("", "storage").unwrap(), "text");
    }

    #[tokio::test]
    async fn composite_membership_is_idempotent_and_removes_only_target_pair() {
        let db = setup_database().await;
        CollectionsRepository::add_games_to_collections(&db, vec![id(1)], vec![id(10), id(20)])
            .await
            .unwrap();
        CollectionsRepository::add_games_to_collections(&db, vec![id(1)], vec![id(10), id(20)])
            .await
            .unwrap();
        assert_eq!(
            CollectionsRepository::get_game_collection_ids(&db, id(1))
                .await
                .unwrap(),
            vec![id(10), id(20)]
        );
        CollectionsRepository::set_game_collections(&db, id(1), vec![id(20)])
            .await
            .unwrap();
        assert_eq!(
            CollectionsRepository::get_game_collection_ids(&db, id(1))
                .await
                .unwrap(),
            vec![id(20)]
        );
        assert_eq!(
            CollectionsRepository::get_games_in_collection(&db, id(10))
                .await
                .unwrap(),
            vec![id(2), id(3)]
        );
    }

    #[tokio::test]
    async fn reorder_only_changes_target_sort_orders() {
        let db = setup_database().await;
        let mut expected = all_links(&db).await;
        expected[0].sort_order = 1;
        expected[1].sort_order = 2;
        expected[2].sort_order = 0;

        CollectionsRepository::reorder_category_games(&db, vec![id(3), id(1), id(2)], id(10))
            .await
            .unwrap();
        assert_eq!(all_links(&db).await, expected);

        // 同一顺序重复提交不改变关联记录及其创建时间。
        CollectionsRepository::reorder_category_games(&db, vec![id(3), id(1), id(2)], id(10))
            .await
            .unwrap();
        assert_eq!(all_links(&db).await, expected);
    }

    #[tokio::test]
    async fn reorder_rejects_invalid_members_without_writes() {
        let db = setup_database().await;
        let original = all_links(&db).await;
        for ids in [
            vec![id(1), id(2)],
            vec![id(1), id(2), id(3), id(4)],
            vec![id(3), id(3), id(1)],
            vec![id(3), id(2), id(4)],
            vec![id(3), id(2), id(999)],
            vec![],
        ] {
            assert!(
                CollectionsRepository::reorder_category_games(&db, ids, id(10))
                    .await
                    .is_err()
            );
            assert_eq!(all_links(&db).await, original);
        }
    }

    #[tokio::test]
    async fn reorder_validates_category_even_for_empty_order() {
        let db = setup_database().await;
        let original = all_links(&db).await;
        for category_id in [id(9999), id(999), id(1)] {
            assert!(
                CollectionsRepository::reorder_category_games(&db, vec![], category_id)
                    .await
                    .is_err()
            );
        }
        CollectionsRepository::reorder_category_games(&db, vec![], id(30))
            .await
            .unwrap();
        assert_eq!(all_links(&db).await, original);
    }
}
