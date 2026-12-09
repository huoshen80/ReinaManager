use std::collections::BTreeMap;

use reinacli::Request;
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, Statement};
use serde_json::{Map, Value, json};

use crate::database::dto::{UpdateCollectionData, UpdateGameData};
use crate::database::repository::games_repository::GamesRepository;
use crate::database::service;
use crate::entity::collections;

pub(super) async fn execute(db: &DatabaseConnection, request: Request) -> Result<Value, String> {
    match request {
        Request::Ping => {
            Ok(json!({"application": "ReinaManager", "version": env!("CARGO_PKG_VERSION")}))
        }
        Request::GamesList {
            query,
            limit,
            offset,
        } => list_games(db, query, limit, offset).await,
        Request::GameGet { id } => {
            positive_id(id)?;
            encode(service::get_game_data(db, id).await?.ok_or("游戏不存在")?)
        }
        Request::GameUpdate { id, updates } => {
            positive_id(id)?;
            let (updates, custom_patch) = parse_updates(updates)?;
            encode(service::update_game_fields(db, id, updates, custom_patch).await?)
        }
        Request::CollectionsList { parent_id } => {
            if let Some(id) = parent_id {
                let parent = collection(db, id).await?;
                if parent.parent_id.is_some() {
                    return Err("只能列出根分组下的分类".into());
                }
                encode(service::get_category_data(db, id, None, None).await?)
            } else {
                encode(service::get_root_collection_data(db, None, None).await?)
            }
        }
        Request::CollectionCreate { name, parent_id } => {
            collection_name(&name)?;
            if let Some(id) = parent_id
                && collection(db, id).await?.parent_id.is_some()
            {
                return Err("分类必须创建在根分组下".into());
            }
            encode(service::create_collection_data(db, name, parent_id, 0, None).await?)
        }
        Request::CollectionRename { id, name } => {
            collection_name(&name)?;
            collection(db, id).await?;
            encode(
                service::update_collection_data(
                    db,
                    id,
                    UpdateCollectionData {
                        name: Some(name),
                        parent_id: None,
                        sort_order: None,
                        icon: None,
                    },
                )
                .await?,
            )
        }
        Request::CollectionGames { id } => {
            category(db, id).await?;
            encode(service::get_collection_game_data(db, id).await?)
        }
        Request::CollectionAdd { id, game_ids } => {
            validate_members(db, id, &game_ids).await?;
            service::add_collection_game_data(db, game_ids, vec![id]).await?;
            Ok(json!({"collection_id": id}))
        }
        Request::CollectionRemove { id, game_ids } => {
            validate_members(db, id, &game_ids).await?;
            let removed = service::remove_collection_game_data(db, game_ids, id).await?;
            Ok(json!({"collection_id": id, "removed": removed}))
        }
    }
}

fn encode(value: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| format!("序列化执行结果失败: {error}"))
}

fn positive_id(id: i32) -> Result<(), String> {
    if id <= 0 {
        return Err("ID 必须是正整数".into());
    }
    Ok(())
}

fn collection_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > 200 {
        return Err("合集名称不能为空，且不能超过 200 字符".into());
    }
    Ok(())
}

async fn collection(db: &DatabaseConnection, id: i32) -> Result<collections::Model, String> {
    positive_id(id)?;
    collections::Entity::find_by_id(id)
        .one(db)
        .await
        .map_err(|e| format!("查询合集失败: {e}"))?
        .ok_or_else(|| "合集不存在".into())
}

async fn category(db: &DatabaseConnection, id: i32) -> Result<(), String> {
    if collection(db, id).await?.parent_id.is_none() {
        return Err("游戏成员操作只能用于分类，不能用于根分组".into());
    }
    Ok(())
}

async fn validate_members(
    db: &DatabaseConnection,
    id: i32,
    game_ids: &[i32],
) -> Result<(), String> {
    category(db, id).await?;
    if game_ids.is_empty() || game_ids.len() > 100 {
        return Err("每次操作需要提供 1 至 100 个游戏 ID".into());
    }
    for game_id in game_ids {
        positive_id(*game_id)?;
        if service::get_game_data(db, *game_id).await?.is_none() {
            return Err(format!("游戏不存在: {game_id}"));
        }
    }
    Ok(())
}

/// 对外只接受字段补丁，不允许借通用 DTO 清空其它个人资料或修改来源快照。
fn parse_updates(value: Value) -> Result<(UpdateGameData, Option<Map<String, Value>>), String> {
    let mut object = value
        .as_object()
        .cloned()
        .ok_or("更新内容必须是 JSON 对象")?;
    if object.is_empty() {
        return Err("更新内容不能为空".into());
    }
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "custom_data" | "clear" | "localpath" | "executable"
        ) {
            return Err(format!("不支持修改字段: {key}"));
        }
    }
    if let Some(status) = object.get("clear")
        && !status.is_null()
        && !status.as_i64().is_some_and(|v| (1..=5).contains(&v))
    {
        return Err("游玩状态必须是 1 至 5 或 null".into());
    }
    for field in ["localpath", "executable"] {
        if let Some(value) = object.get(field) {
            validate_text(value, field, 4096)?;
        }
    }
    let patch = object
        .remove("custom_data")
        .map(|value| {
            let patch = value
                .as_object()
                .cloned()
                .ok_or("custom_data 必须是字段补丁对象")?;
            if patch.is_empty() {
                return Err("custom_data 补丁不能为空".to_string());
            }
            for (key, value) in &patch {
                match key.as_str() {
                    "name" | "developer" => validate_text(value, key, 1000)?,
                    "summary" => validate_text(value, key, 16000)?,
                    "aliases" | "tags" => {
                        if !value.is_null() {
                            let values = value
                                .as_array()
                                .ok_or_else(|| format!("{key} 必须是字符串数组或 null"))?;
                            if values.len() > 100 {
                                return Err(format!("{key} 最多包含 100 项"));
                            }
                            for item in values {
                                if !item.is_string() {
                                    return Err(format!("{key} 必须是字符串数组"));
                                }
                                validate_text(item, key, 1000)?;
                            }
                        }
                    }
                    _ => return Err(format!("不支持修改自定义字段: {key}")),
                }
            }
            Ok(patch)
        })
        .transpose()?;
    let updates = serde_json::from_value(Value::Object(object))
        .map_err(|e| format!("更新字段格式无效: {e}"))?;
    Ok((updates, patch))
}

fn validate_text(value: &Value, field: &str, max: usize) -> Result<(), String> {
    if value.is_null() {
        return Ok(());
    }
    let text = value
        .as_str()
        .ok_or_else(|| format!("{field} 必须是字符串或 null"))?;
    if text.chars().count() > max || text.contains('\0') {
        return Err(format!("{field} 过长或包含无效字符"));
    }
    Ok(())
}

#[derive(Default)]
struct CatalogGame {
    status: Option<i32>,
    custom_name: Option<String>,
    names: Vec<(usize, u8, String)>,
    aliases: Vec<String>,
}

async fn list_games(
    db: &DatabaseConnection,
    query: Option<String>,
    limit: u32,
    offset: u32,
) -> Result<Value, String> {
    if !(1..=100).contains(&limit) || offset > 1_000_000 {
        return Err("limit 必须是 1 至 100，offset 不能超过 1000000".into());
    }
    let query = query.unwrap_or_default().trim().to_lowercase();
    if query.chars().count() > 256 {
        return Err("搜索词不能超过 256 字符".into());
    }
    // 只加载检索投影，避免简介、路径和来源完整快照进入全库列表。
    let rows = db
        .query_all_raw(Statement::from_string(
            db.get_database_backend(),
            r#"
        SELECT g.id, g.clear, json_extract(g.custom_data, '$.name') AS custom_name,
            json_extract(g.custom_data, '$.aliases') AS custom_aliases, s.source,
            json_extract(s.data, '$.name') AS source_name,
            json_extract(s.data, '$.name_cn') AS source_name_cn,
            json_extract(s.data, '$.aliases') AS source_aliases
        FROM games g LEFT JOIN game_sources s ON s.game_id = g.id
        ORDER BY g.id ASC, s.source ASC
    "#,
        ))
        .await
        .map_err(|e| format!("查询游戏目录失败: {e}"))?;
    let mut games: BTreeMap<i32, CatalogGame> = BTreeMap::new();
    for row in rows {
        let id: i32 = row.try_get("", "id").map_err(|e| e.to_string())?;
        let game = games.entry(id).or_default();
        game.status = row.try_get("", "clear").map_err(|e| e.to_string())?;
        game.custom_name = row
            .try_get::<Option<String>>("", "custom_name")
            .map_err(|e| e.to_string())?
            .filter(|name| !name.trim().is_empty());
        for field in ["custom_aliases", "source_aliases"] {
            if let Some(raw) = row
                .try_get::<Option<String>>("", field)
                .map_err(|e| e.to_string())?
                && let Ok(Value::Array(values)) = serde_json::from_str::<Value>(&raw)
            {
                game.aliases.extend(
                    values
                        .into_iter()
                        .filter_map(|v| v.as_str().map(str::to_string)),
                );
            }
        }
        let source = row
            .try_get::<Option<String>>("", "source")
            .map_err(|e| e.to_string())?;
        if let Some(source) = source {
            let priority = GamesRepository::MIXED_BASIC_SOURCE_PRIORITY
                .iter()
                .position(|s| *s == source)
                .unwrap_or(usize::MAX);
            for field in ["source_name_cn", "source_name"] {
                if let Some(name) = row
                    .try_get::<Option<String>>("", field)
                    .map_err(|e| e.to_string())?
                    .filter(|name| !name.trim().is_empty())
                {
                    game.names
                        .push((priority, u8::from(field == "source_name"), name));
                }
            }
        }
    }
    let mut matches = Vec::new();
    for (id, mut game) in games {
        game.names.sort_by_key(|entry| (entry.1, entry.0));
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
        let name = game
            .custom_name
            .or_else(|| game.names.first().map(|v| v.2.clone()));
        matches.push(json!({"id": id, "name": name, "clear": game.status}));
    }
    let total = matches.len();
    let items = matches
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect::<Vec<_>>();
    let next = offset as usize + items.len();
    Ok(
        json!({"items": items, "total": total, "limit": limit, "offset": offset,
        "next_offset": if next < total { Some(next) } else { None }}),
    )
}
