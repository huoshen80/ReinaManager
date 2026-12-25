use crate::database::service;
use std::collections::HashSet;
use uuid::Uuid;

use crate::database::dto::FullGameData;
use crate::database::preferences::DisplaySettings;
use crate::database::repository::collections_repository::CollectionsRepository;
use crate::database::repository::games_repository::{
    GameType, GamesRepository, SortOption, SortOrder,
};
use sea_orm::DatabaseConnection;
use serde::Serialize;

#[derive(Default)]
pub(crate) enum GameSort {
    #[default]
    AddedAt,
    Manual,
    By(SortOption),
}

#[derive(Default)]
pub(crate) struct GameFilters {
    pub statuses: Vec<i32>,
    pub tags: Vec<String>,
    pub collection_id: Option<Uuid>,
    pub group_id: Option<Uuid>,
    pub game_type: Option<GameType>,
    pub sort: GameSort,
    pub order: Option<SortOrder>,
    pub nsfw: Option<bool>,
}

#[derive(Serialize)]
pub(crate) struct GameSummary {
    pub id: Uuid,
    pub name: Option<String>,
    pub clear: Option<i32>,
}

#[derive(Serialize)]
pub(crate) struct GamePage {
    pub items: Vec<GameSummary>,
    pub total: usize,
    pub limit: u32,
    pub offset: u32,
    pub next_offset: Option<usize>,
}

impl FullGameData {
    fn display_name(&self, settings: &DisplaySettings) -> Option<&str> {
        crate::database::display::display_name(
            self.custom_data.as_ref().and_then(|c| c.name.as_deref()),
            self.display.name.as_deref(),
            self.display.name_cn.as_deref(),
            settings.language == "zh-CN",
            settings.prefer_original_name,
        )
    }

    fn matches_query(&self, query: &str) -> bool {
        self.display
            .search_names
            .iter()
            .any(|name| name.to_lowercase().contains(query))
    }
}

pub(crate) async fn list_games(
    db: &DatabaseConnection,
    query: Option<String>,
    limit: u32,
    offset: u32,
    options: GameFilters,
) -> Result<GamePage, String> {
    if limit > 100 || offset > 1_000_000 || (limit == 0 && offset != 0) {
        return Err(
            "limit 必须是 0 至 100，offset 不能超过 1000000；limit 为 0 时 offset 必须为 0".into(),
        );
    }
    let query = query.unwrap_or_default().trim().to_lowercase();
    if query.chars().count() > 256 || query.contains('\0') {
        return Err("搜索词不能超过 256 字符或包含空字符".into());
    }
    if options.statuses.len() > 100
        || options
            .statuses
            .iter()
            .any(|status| !(1..=5).contains(status))
    {
        return Err("状态只能为 1 至 5，最多提供 100 项".into());
    }
    if options.tags.len() > 100
        || options
            .tags
            .iter()
            .any(|tag| tag.trim().is_empty() || tag.chars().count() > 200 || tag.contains('\0'))
    {
        return Err("标签不能为空或超过 200 字符，最多提供 100 个标签".into());
    }
    let tags: HashSet<String> = options
        .tags
        .iter()
        .map(|tag| tag.trim().to_lowercase())
        .collect();
    let order = options.order.unwrap_or(SortOrder::Asc);
    let sort_option = match options.sort {
        GameSort::By(sort) => sort,
        GameSort::AddedAt | GameSort::Manual => SortOption::Addtime,
    };
    if matches!(options.sort, GameSort::Manual) && options.collection_id.is_none() {
        return Err("手动排序需要指定 collection 分类".into());
    }
    let category = match options.collection_id {
        Some(id) => Some(service::get_collection_game_data(db, id).await?),
        None => None,
    };
    let group = match options.group_id {
        Some(id) => {
            service::require_group(db, id).await?;
            Some(
                CollectionsRepository::group_game_ids(db, id)
                    .await
                    .map_err(|e| format!("查询分组成员失败: {e}"))?,
            )
        }
        None => None,
    };
    // 排序和所有分页批次使用同一份展示偏好。
    let settings = DisplaySettings::read();
    let mut ordered_ids = GamesRepository::find_ids_with_name_preferences(
        db,
        options.game_type.unwrap_or(GameType::All),
        sort_option,
        order,
        Some(settings.language.clone()),
        settings.names(),
    )
    .await
    .map_err(|e| e.to_string())?;
    if !options.statuses.is_empty() {
        let ids = GamesRepository::ids_by_status(db, &options.statuses)
            .await
            .map_err(|e| format!("查询游戏状态失败: {e}"))?;
        ordered_ids.retain(|id| ids.contains(id));
    }
    if let Some(mut category) = category {
        if matches!(options.sort, GameSort::Manual) {
            let allowed: HashSet<_> = ordered_ids.into_iter().collect();
            category.retain(|id| allowed.contains(id));
            if matches!(order, SortOrder::Desc) {
                category.reverse();
            }
            ordered_ids = category;
        } else {
            let members: HashSet<_> = category.into_iter().collect();
            ordered_ids.retain(|id| members.contains(id));
        }
    }
    if let Some(group) = group {
        ordered_ids.retain(|id| group.contains(id));
    }
    // 只有依赖来源数据的条件需要读取全部候选。普通查询先分页，搜索则分批读取以限制峰值内存。
    let needs_filter = !query.is_empty() || !tags.is_empty() || options.nsfw.is_some();
    let start = offset as usize;
    let end = if limit == 0 {
        usize::MAX
    } else {
        start + limit as usize
    };
    let mut total = if needs_filter { 0 } else { ordered_ids.len() };
    let ids = if needs_filter {
        &ordered_ids[..]
    } else {
        &ordered_ids[start.min(total)..end.min(total)]
    };
    let mut items = Vec::new();
    for chunk in ids.chunks(256) {
        let games = GamesRepository::find_full_games_in_order(db, chunk, &settings)
            .await
            .map_err(|e| format!("查询游戏目录失败: {e}"))?;
        for game in games {
            if !query.is_empty() && !game.matches_query(&query) {
                continue;
            }
            if options
                .nsfw
                .is_some_and(|expected| expected != game.display.nsfw)
            {
                continue;
            }
            if !tags.is_empty() {
                let game_tags = game
                    .display
                    .tags
                    .iter()
                    .map(|tag| tag.trim().to_lowercase())
                    .collect();
                if !tags.is_subset(&game_tags) {
                    continue;
                }
            }
            if needs_filter {
                total += 1;
                if total <= start || total > end {
                    continue;
                }
            }
            items.push(GameSummary {
                id: game.id,
                name: game.display_name(&settings).map(str::to_owned),
                clear: game.clear,
            });
        }
    }
    let next = offset as usize + items.len();
    Ok(GamePage {
        items,
        total,
        limit,
        offset,
        next_offset: (next < total).then_some(next),
    })
}
#[cfg(test)]
mod tests;
