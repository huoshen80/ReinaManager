use std::collections::{BTreeMap, HashMap, HashSet};

use reinacli::GameListOptions;
use sea_orm::{ConnectionTrait, DatabaseConnection, Statement};
use serde_json::{Value, json};

use crate::database::repository::games_repository::{
    GameType, GamesRepository, SortOption, SortOrder,
};
use crate::database::service;

const TAG_SOURCES: [&str; 6] = ["bgm", "hikarinagi", "dlsite", "erogamescape", "vndb", "kun"];

#[derive(Default)]
struct SourceProjection {
    tags: Vec<String>,
    nsfw: Option<bool>,
}

#[derive(Default)]
struct CatalogGame {
    status: Option<i32>,
    id_type: String,
    custom_name: Option<String>,
    names: Vec<(String, bool, String)>,
    aliases: Vec<String>,
    custom_tags: Vec<String>,
    custom_nsfw: Option<bool>,
    sources: BTreeMap<String, SourceProjection>,
}

fn strings(raw: Option<String>) -> Vec<String> {
    raw.and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default()
}

impl CatalogGame {
    fn display_name(&self) -> Option<&str> {
        let field = |chinese| {
            let from_source = |source: &str| {
                self.names
                    .iter()
                    .find(|(key, cn, _)| key == source && *cn == chinese)
                    .map(|(_, _, name)| name.as_str())
            };
            if self.id_type == "mixed" {
                GamesRepository::MIXED_BASIC_SOURCE_PRIORITY
                    .iter()
                    .find_map(|source| from_source(source))
            } else {
                from_source(&self.id_type)
            }
        };
        self.custom_name
            .as_deref()
            .or_else(|| field(true))
            .or_else(|| field(false))
    }

    fn tags_and_nsfw(&self) -> (HashSet<String>, bool) {
        let mut tags = self.custom_tags.clone();
        let source = if self.id_type == "mixed" {
            for source in TAG_SOURCES {
                if let Some(data) = self.sources.get(source) {
                    tags.extend(data.tags.iter().cloned());
                }
            }
            GamesRepository::MIXED_BASIC_SOURCE_PRIORITY
                .iter()
                .find_map(|source| self.sources.get(*source))
        } else if matches!(self.id_type.as_str(), "custom" | "Whitecloud" | "Playnite") {
            None
        } else if GamesRepository::MIXED_BASIC_SOURCE_PRIORITY.contains(&self.id_type.as_str()) {
            let source = self.sources.get(&self.id_type);
            if let Some(source) = source {
                tags.extend(source.tags.iter().cloned());
            }
            source
        } else {
            let source = self.sources.values().next();
            if let Some(source) = source {
                tags.extend(source.tags.iter().cloned());
            }
            source
        };
        // 与 GUI 一致：明确的自定义标记优先，其次主来源，最后才按展示标签推断。
        let nsfw = self
            .custom_nsfw
            .or_else(|| source.and_then(|source| source.nsfw))
            .unwrap_or_else(|| {
                !tags.is_empty()
                    && (tags.iter().any(|tag| tag.contains("R18") || tag == "拔作")
                        || (tags.iter().all(|tag| tag.is_ascii())
                            && !tags.iter().any(|tag| tag == "No Sexual Content")))
            });
        (
            tags.into_iter()
                .map(|tag| tag.trim().to_lowercase())
                .collect(),
            nsfw,
        )
    }
}

async fn scope_ids(db: &DatabaseConnection, id: i32, group: bool) -> Result<HashSet<i32>, String> {
    if id <= 0 {
        return Err("分组和分类 ID 必须为正整数".into());
    }
    let collection = service::get_collection_data(db, id)
        .await?
        .ok_or("分组或分类不存在")?;
    if group != collection.parent_id.is_none() {
        return Err("group 必须是根分组，collection 必须是分类".into());
    }
    if !group {
        return Ok(service::get_collection_game_data(db, id)
            .await?
            .into_iter()
            .collect());
    }
    let rows = db.query_all_raw(Statement::from_sql_and_values(db.get_database_backend(),
        "SELECT DISTINCT l.game_id FROM game_collection_link l JOIN collections c ON c.id = l.collection_id WHERE c.parent_id = ?", [id.into()]))
        .await.map_err(|e| format!("查询分组成员失败: {e}"))?;
    rows.into_iter()
        .map(|row| row.try_get("", "game_id").map_err(|e| e.to_string()))
        .collect()
}

pub(super) async fn list_games(
    db: &DatabaseConnection,
    query: Option<String>,
    limit: u32,
    offset: u32,
    options: GameListOptions,
) -> Result<Value, String> {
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
    let game_type: GameType =
        serde_json::from_value(json!(options.game_type.as_deref().unwrap_or("all")))
            .map_err(|_| "无效的游戏类型")?;
    let sort = options.sort.as_deref().unwrap_or("id");
    let order: SortOrder = serde_json::from_value(json!(options.order.as_deref().unwrap_or("asc")))
        .map_err(|_| "排序方向只能为 asc 或 desc")?;
    let sort_option: SortOption =
        serde_json::from_value(json!(if matches!(sort, "id" | "manual") {
            "addtime"
        } else {
            sort
        }))
        .map_err(|_| "无效的游戏排序字段")?;
    if sort == "manual" && options.collection_id.is_none() {
        return Err("手动排序需要指定 collection 分类".into());
    }
    let mut scopes = Vec::new();
    if let Some(id) = options.collection_id {
        scopes.push(scope_ids(db, id, false).await?);
    }
    if let Some(id) = options.group_id {
        scopes.push(scope_ids(db, id, true).await?);
    }
    // 复用 GUI 的类型与排序规则；仅传入与 CLI 中文名称投影一致的默认名称偏好。
    let mut ordered_ids = service::find_game_ids_data(
        db,
        game_type,
        sort_option,
        order,
        Some("zh-CN".into()),
        None,
    )
    .await?;
    if sort == "id" {
        ordered_ids.sort_unstable();
        if matches!(order, SortOrder::Desc) {
            ordered_ids.reverse();
        }
    }
    if sort == "manual" {
        let matching_types: HashSet<i32> = ordered_ids.into_iter().collect();
        ordered_ids =
            service::get_collection_game_data(db, options.collection_id.expect("已校验分类"))
                .await?;
        ordered_ids.retain(|id| matching_types.contains(id));
        if matches!(order, SortOrder::Desc) {
            ordered_ids.reverse();
        }
    }
    let order_by_id: HashMap<i32, usize> = ordered_ids
        .into_iter()
        .enumerate()
        .map(|(index, id)| (id, index))
        .collect();
    // 列表只加载筛选投影，简介、路径和原始来源快照不会进入全库响应。
    let rows = db
        .query_all_raw(Statement::from_string(
            db.get_database_backend(),
            r#"
        SELECT g.id, g.clear, g.id_type,
            json_extract(g.custom_data, '$.name') AS custom_name,
            json_extract(g.custom_data, '$.aliases') AS custom_aliases,
            json_extract(g.custom_data, '$.tags') AS custom_tags,
            json_extract(g.custom_data, '$.nsfw') AS custom_nsfw,
            s.source, s.data IS NOT NULL AS has_source_data,
            json_extract(s.data, '$.name') AS source_name,
            json_extract(s.data, '$.name_cn') AS source_name_cn,
            json_extract(s.data, '$.aliases') AS source_aliases,
            json_extract(s.data, '$.tags') AS source_tags,
            json_extract(s.data, '$.nsfw') AS source_nsfw
        FROM games g LEFT JOIN game_sources s ON s.game_id = g.id
        ORDER BY g.id ASC, s.source ASC
    "#,
        ))
        .await
        .map_err(|e| format!("查询游戏目录失败: {e}"))?;
    let mut games: BTreeMap<i32, CatalogGame> = BTreeMap::new();
    for row in rows {
        let id: i32 = row.try_get("", "id").map_err(|e| e.to_string())?;
        if !order_by_id.contains_key(&id) || scopes.iter().any(|scope| !scope.contains(&id)) {
            continue;
        }
        let game = games.entry(id).or_default();
        game.status = row.try_get("", "clear").map_err(|e| e.to_string())?;
        game.id_type = row.try_get("", "id_type").map_err(|e| e.to_string())?;
        game.custom_name = row
            .try_get::<Option<String>>("", "custom_name")
            .map_err(|e| e.to_string())?
            .filter(|name| !name.trim().is_empty());
        game.custom_tags = strings(row.try_get("", "custom_tags").map_err(|e| e.to_string())?);
        game.custom_nsfw = row.try_get("", "custom_nsfw").map_err(|e| e.to_string())?;
        for field in ["custom_aliases", "source_aliases"] {
            game.aliases
                .extend(strings(row.try_get("", field).map_err(|e| e.to_string())?));
        }
        if let Some(source) = row
            .try_get::<Option<String>>("", "source")
            .map_err(|e| e.to_string())?
        {
            if row
                .try_get::<bool>("", "has_source_data")
                .map_err(|e| e.to_string())?
            {
                let source_tags = if source == "ymgal" {
                    Vec::new()
                } else {
                    strings(row.try_get("", "source_tags").map_err(|e| e.to_string())?)
                };
                game.sources.insert(
                    source.clone(),
                    SourceProjection {
                        tags: source_tags,
                        nsfw: row.try_get("", "source_nsfw").map_err(|e| e.to_string())?,
                    },
                );
            }
            for field in ["source_name_cn", "source_name"] {
                if let Some(name) = row
                    .try_get::<Option<String>>("", field)
                    .map_err(|e| e.to_string())?
                    .filter(|name| !name.trim().is_empty())
                {
                    game.names
                        .push((source.clone(), field == "source_name_cn", name));
                }
            }
        }
    }
    let mut matches = Vec::new();
    for (id, game) in games {
        if !options.statuses.is_empty() && !options.statuses.contains(&game.status.unwrap_or(1)) {
            continue;
        }
        if !tags.is_empty() || options.nsfw.is_some() {
            let (game_tags, nsfw) = game.tags_and_nsfw();
            if !tags.is_subset(&game_tags) || options.nsfw.is_some_and(|expected| expected != nsfw)
            {
                continue;
            }
        }
        let names = game
            .custom_name
            .iter()
            .chain(game.names.iter().map(|v| &v.2));
        if !query.is_empty()
            && !names
                .chain(game.aliases.iter())
                .any(|v| v.to_lowercase().contains(&query))
        {
            continue;
        }
        let name = game.display_name();
        matches.push((id, json!({"id":id,"name":name,"clear":game.status})));
    }
    matches.sort_by_key(|(id, _)| order_by_id[id]);
    let total = matches.len();
    let items = matches
        .into_iter()
        .skip(offset as usize)
        .take(if limit == 0 {
            usize::MAX
        } else {
            limit as usize
        })
        .map(|(_, item)| item)
        .collect::<Vec<_>>();
    let next = offset as usize + items.len();
    Ok(
        json!({"items":items,"total":total,"limit":limit,"offset":offset,"next_offset":if next < total { Some(next) } else { None }}),
    )
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
