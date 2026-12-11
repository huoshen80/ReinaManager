use reinacli::Request;
use sea_orm::DatabaseConnection;
use serde_json::{Map, Value, json};

use crate::database::dto::{InsertGameData, UpdateCollectionData, UpdateGameData};
use crate::database::service;
use crate::entity::collections;

pub(super) async fn execute(db: &DatabaseConnection, request: Request) -> Result<Value, String> {
    match request {
        Request::Metadata { .. } => Err("在线元数据请求需要元数据后台".into()),
        Request::Ping => {
            Ok(json!({"application": "ReinaManager", "version": env!("CARGO_PKG_VERSION")}))
        }
        Request::GamesList {
            query,
            limit,
            offset,
            options,
        } => super::catalog::list_games(db, query, limit, offset, options).await,
        Request::GameCreate { game } => {
            encode(service::insert_game_data(db, parse_game(game)?).await?)
        }
        Request::GamesImport { games } => {
            let games = games.as_array().ok_or("批量新增内容必须是 JSON 数组")?;
            if games.is_empty() || games.len() > 100 {
                return Err("每次批量新增需要 1 至 100 个游戏".into());
            }
            let games = games
                .iter()
                .cloned()
                .map(parse_game)
                .collect::<Result<Vec<_>, _>>()?;
            encode(service::insert_games_data(db, games).await?)
        }
        Request::GamesDelete { ids } => {
            validate_game_ids(db, &ids, false).await?;
            Ok(json!({"deleted": service::delete_games_data(db, ids).await?}))
        }
        Request::GameCollections { id } => {
            validate_game_ids(db, &[id], false).await?;
            encode(service::get_game_collection_ids_data(db, id).await?)
        }
        Request::GameSetCollections { id, collection_ids } => {
            validate_game_ids(db, &[id], false).await?;
            if collection_ids.len() > 100 {
                return Err("每次最多设置 100 个分类".into());
            }
            for collection_id in &collection_ids {
                category(db, *collection_id).await?;
            }
            service::set_game_collections_data(db, id, collection_ids).await?;
            Ok(json!({"game_id": id}))
        }
        Request::GameGet { id } => {
            positive_id(id)?;
            encode(service::get_game_data(db, id).await?.ok_or("游戏不存在")?)
        }
        Request::GameUpdate { id, updates } => {
            positive_id(id)?;
            let (updates, custom_patch) = parse_updates(updates)?;
            encode(service::update_game_fields(db, id, updates, custom_patch).await?)
        }
        Request::CollectionsList {
            parent_id,
            sort,
            order,
        } => {
            let sort = sort
                .map(|s| serde_json::from_value(json!(s)).map_err(|_| "无效的收藏排序字段"))
                .transpose()?;
            let order = order
                .map(|s| serde_json::from_value(json!(s)).map_err(|_| "无效的排序方向"))
                .transpose()?;
            if let Some(id) = parent_id {
                let parent = collection(db, id).await?;
                if parent.parent_id.is_some() {
                    return Err("只能列出根分组下的分类".into());
                }
                encode(service::get_category_data(db, id, sort, order).await?)
            } else {
                encode(service::get_root_collection_data(db, sort, order).await?)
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
        Request::CollectionGet { id } => encode(collection(db, id).await?),
        Request::CollectionUpdate { id, updates } => {
            let existing = collection(db, id).await?;
            let updates = updates.as_object().ok_or("收藏更新必须是 JSON 对象")?;
            if updates.is_empty() {
                return Err("收藏更新不能为空".into());
            }
            for key in updates.keys() {
                if !matches!(key.as_str(), "name" | "parent_id" | "icon") {
                    return Err(format!("不支持修改收藏字段: {key}"));
                }
            }
            if let Some(name) = updates.get("name") {
                collection_name(name.as_str().ok_or("name 必须是字符串")?)?;
            }
            if let Some(parent) = updates.get("parent_id") {
                let parent_id = parent
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .ok_or("只能把分类移动到已有根分组，parent_id 必须为正整数")?;
                if existing.parent_id.is_none() || parent_id == id {
                    return Err("只允许分类在根分组之间移动".into());
                }
                if collection(db, parent_id).await?.parent_id.is_some() {
                    return Err("目标父级必须是根分组".into());
                }
            }
            if let Some(icon) = updates.get("icon") {
                validate_text(icon, "icon", 1000)?;
            }
            let data = UpdateCollectionData {
                name: updates
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                parent_id: updates
                    .get("parent_id")
                    .map(|v| Some(v.as_i64().unwrap() as i32)),
                // 分组和分类暂未开放手动排序，CLI 与前端一样不更新此字段。
                sort_order: None,
                icon: updates.get("icon").map(|v| v.as_str().map(str::to_string)),
            };
            encode(service::update_collection_data(db, id, data).await?)
        }
        Request::CollectionDelete { id } => {
            collection(db, id).await?;
            Ok(json!({"deleted": service::delete_collection_data(db, id).await?}))
        }
        Request::CollectionSetGames { id, game_ids } => {
            category(db, id).await?;
            validate_game_ids(db, &game_ids, true).await?;
            service::update_category_games_data(db, game_ids, id).await?;
            Ok(json!({"collection_id": id}))
        }
        Request::CollectionReorder { id, game_ids } => {
            category(db, id).await?;
            // 仓储在事务内验证完整成员集合，不能把筛选子集当成全部顺序。
            service::reorder_category_games_data(db, game_ids, id).await?;
            Ok(json!({"collection_id": id}))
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
    service::get_collection_data(db, id)
        .await?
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
    validate_game_ids(db, game_ids, false).await
}

async fn validate_game_ids(
    db: &DatabaseConnection,
    game_ids: &[i32],
    allow_empty: bool,
) -> Result<(), String> {
    let maximum = if allow_empty { 10000 } else { 100 };
    if (!allow_empty && game_ids.is_empty()) || game_ids.len() > maximum {
        return Err(format!("游戏 ID 列表数量无效，最多允许 {maximum} 项"));
    }
    for game_id in game_ids {
        positive_id(*game_id)?;
        if service::get_game_data(db, *game_id).await?.is_none() {
            return Err(format!("游戏不存在: {game_id}"));
        }
    }
    Ok(())
}

fn parse_game(value: Value) -> Result<InsertGameData, String> {
    let mut object = value
        .as_object()
        .cloned()
        .ok_or("新增游戏必须是 JSON 对象")?;
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "id_type"
                | "date"
                | "localpath"
                | "executable"
                | "launch_type"
                | "steam_launch_id"
                | "savepath"
                | "autosave"
                | "maxbackups"
                | "clear"
                | "le_launch"
                | "magpie"
                | "custom_data"
                | "sources"
        ) {
            return Err(format!("不支持的新增字段: {key}"));
        }
    }
    object.entry("id_type").or_insert(json!("custom"));
    object.entry("clear").or_insert(json!(1));
    let mut validation = object.clone();
    if validation.get("custom_data").is_some_and(Value::is_null) {
        validation.remove("custom_data");
    }
    if let Some(sources) = validation.remove("sources") {
        validation.insert("upsert_sources".into(), sources);
    }
    parse_updates(Value::Object(validation))?;
    let game: InsertGameData = serde_json::from_value(Value::Object(object))
        .map_err(|e| format!("新增游戏格式无效: {e}"))?;
    if game
        .custom_data
        .as_ref()
        .and_then(|c| c.name.as_ref())
        .is_none_or(|n| n.trim().is_empty())
        && game.sources.is_empty()
    {
        return Err("新增游戏需要自定义名称或来源元数据".into());
    }
    Ok(game)
}

/// 保留字段补丁语义，复用通用 DTO 和 service 处理来源、封面与运行配置。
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
            "custom_data"
                | "clear"
                | "localpath"
                | "executable"
                | "custom_cover_path"
                | "id_type"
                | "date"
                | "launch_type"
                | "steam_launch_id"
                | "savepath"
                | "autosave"
                | "maxbackups"
                | "le_launch"
                | "magpie"
                | "refresh_source_covers"
                | "upsert_sources"
                | "remove_sources"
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
    for field in [
        "localpath",
        "executable",
        "savepath",
        "steam_launch_id",
        "custom_cover_path",
        "id_type",
        "date",
        "launch_type",
    ] {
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
                    "summary" | "user_review" => validate_text(value, key, 16000)?,
                    "nsfw" if value.is_null() || value.is_boolean() => {}
                    "user_rating"
                        if value.is_null()
                            || value
                                .as_f64()
                                .is_some_and(|rating| (0.0..=10.0).contains(&rating)) => {}
                    "cover_source" => {
                        validate_text(value, key, 30)?;
                        if !value.is_null() {
                            serde_json::from_value::<crate::entity::custom_data::SourceType>(
                                value.clone(),
                            )
                            .map_err(|_| "封面来源无效".to_string())?;
                        }
                    }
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
    let updates: UpdateGameData = serde_json::from_value(Value::Object(object))
        .map_err(|e| format!("更新字段格式无效: {e}"))?;
    // 来源快照由调用方提供；错误的展示字段类型会让 GUI 全库索引构建失败。
    for source in updates.upsert_sources.iter().flatten() {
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
                    .is_some_and(|values| values.iter().all(Value::is_string)),
                "rank" | "score" | "average_hours" => value.is_number(),
                "nsfw" => value.is_boolean(),
                _ => true,
            };
            if !valid {
                return Err(format!("来源 {} 的字段 {field} 类型无效", source.source));
            }
        }
    }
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
