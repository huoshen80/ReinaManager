use reinacli::Request;
use sea_orm::DatabaseConnection;
use serde_json::{Map, Value, json};
use tauri::{AppHandle, Manager};

use crate::database::dto::{InsertGameData, UpdateCollectionData, UpdateGameData};
use crate::database::service;

pub(super) async fn execute(db: &DatabaseConnection, request: Request) -> Result<Value, String> {
    execute_with_app(db, request, None).await
}

pub(super) async fn execute_with_app(
    db: &DatabaseConnection,
    request: Request,
    app: Option<&AppHandle>,
) -> Result<Value, String> {
    use crate::game::{launch, monitor};
    match request {
        Request::AppStatus => {
            let app = app.ok_or("主程序未就绪")?;
            let window = app.get_webview_window("main");
            let visible = window
                .as_ref()
                .map(|w| w.is_visible())
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or(false);
            Ok(json!({
                "running": true, "gui": window.is_some(), "visible": visible,
                "headless": window.is_none() && crate::lifecycle::is_headless(std::env::args_os()),
                "game_busy": monitor::has_sessions(),
                "install_busy": app.state::<crate::install::TaskRuntimeState>().is_busy()
            }))
        }
        Request::AppQuit => Err("退出请求需要由主程序处理".into()),
        Request::GamesRunning => encode(monitor::running_games()),
        Request::GameLaunch { id, elapsed } => {
            positive_id(id)?;
            let app = app.ok_or("主程序未就绪")?;
            let mode = if elapsed {
                monitor::TimeTrackingMode::Elapsed
            } else {
                monitor::TimeTrackingMode::Playtime
            };
            match launch::launch_game(app.clone(), app.state(), id as u32, None, mode).await? {
                launch::LaunchResult::Failed { message, .. } => Err(message),
                result => encode(result),
            }
        }
        Request::GameStop { id } => {
            positive_id(id)?;
            if !monitor::is_running(id as u32) {
                return Err("该游戏未在运行中".into());
            }
            #[cfg(target_os = "windows")]
            let result = launch::stop_game(id as u32).await?;
            #[cfg(target_os = "linux")]
            let result = launch::stop_game(app.ok_or("主程序未就绪")?.state(), id as u32).await?;
            encode(result)
        }
        Request::DatabaseBackup => encode(crate::backup::database::backup_library(db).await?),
        Request::DatabaseRestore { .. } => Err("还原请求需要由主程序处理".into()),
        Request::Metadata {
            operation,
            language,
            spoiler_level,
        } => {
            // 仅覆盖本次请求的快照，并发查询和 GUI 继续使用各自的偏好。
            let mut preferences = crate::metadata::service::Preferences::read();
            if let Some(language) = language {
                preferences.language = language;
            }
            if let Some(level) = spoiler_level {
                preferences.spoiler_level = level;
            }
            if let reinacli::MetadataOperation::Search {
                source, sources, ..
            } = &operation
                && !sources.is_empty()
            {
                if source != "mixed" {
                    return Err("仅混合搜索可指定多个来源".into());
                }
                preferences.mixed_sources = sources
                    .iter()
                    .map(|name| crate::metadata::lookup::parse_source(name).map_err(|e| e.message))
                    .collect::<Result<_, _>>()?;
            }
            preferences.validate()?;
            metadata(db, preferences, operation).await
        }
        Request::Ping => {
            Ok(json!({"application": "ReinaManager", "version": env!("CARGO_PKG_VERSION")}))
        }
        Request::StatsSummary => encode(service::statistics_summary(db).await?),
        Request::StatsGame { game_id } => {
            service::require_games(db, &[game_id]).await?;
            encode(service::get_game_statistics_data(db, game_id).await?)
        }
        Request::StatsSessions {
            game_id,
            limit,
            offset,
        } => {
            validate_page(limit, offset)?;
            service::require_games(db, &[game_id]).await?;
            encode(service::get_game_sessions_data(db, game_id, limit, offset).await?)
        }
        Request::StatsRecent { limit, offset } => {
            validate_page(limit, offset)?;
            encode(service::get_recent_sessions_for_all_data(db, None, limit, offset).await?)
        }
        Request::StatsDistribution {
            game_ids,
            start_date,
            end_date,
        } => {
            let scope = (!game_ids.is_empty()).then_some(game_ids);
            encode(
                service::get_statistics_distribution_data(db, scope, start_date, end_date).await?,
            )
        }
        Request::StatsAddSession {
            game_id,
            start_time,
            duration,
        } => {
            let session_id =
                service::create_manual_game_session_data(db, game_id, start_time, duration).await?;
            Ok(json!({"session_id":session_id,"game_id":game_id}))
        }
        Request::StatsDeleteSession { session_id } => {
            let game_id = service::delete_game_session_data(db, session_id).await?;
            Ok(json!({"session_id":session_id,"game_id":game_id}))
        }
        Request::Savedata { game_id } => {
            service::require_games(db, &[game_id]).await?;
            let records = service::get_savedata_records_data(db, game_id).await?;
            Ok(json!({"count":records.len(),"records":records}))
        }
        Request::Scan {
            path,
            max_depth,
            scan_mode,
            scan_executables,
        } => {
            let mode = serde_json::from_value(json!(scan_mode)).map_err(|_| "无效的扫描模式")?;
            encode(
                crate::game::scan::scan_directory_for_games_data(
                    db,
                    path,
                    max_depth,
                    mode,
                    scan_executables,
                )
                .await?,
            )
        }
        Request::Steam {
            shortcut: Some(path),
            exclude_existing,
        } => {
            if exclude_existing {
                return Err("解析快捷方式时不能排除已入库游戏".into());
            }
            let target = crate::game::steam::resolve_steam_shortcut(path).await?;
            Ok(json!({"targets":[target],"warnings":[]}))
        }
        Request::Steam {
            shortcut: None,
            exclude_existing,
        } => {
            encode(crate::game::steam::scan_steam_launch_targets_data(db, exclude_existing).await?)
        }
        Request::GamesBindings { source } => {
            encode(service::get_source_bindings_data(db, source).await?)
        }
        Request::GamesList {
            query,
            limit,
            offset,
            options,
        } => {
            use service::game_query::{GameFilters, GameSort, list_games};
            let sort = match options.sort.as_deref().unwrap_or("id") {
                "id" => GameSort::Id,
                "manual" => GameSort::Manual,
                key => GameSort::By(
                    serde_json::from_value(json!(key)).map_err(|_| "无效的游戏排序字段")?,
                ),
            };
            let filters = GameFilters {
                statuses: options.statuses,
                tags: options.tags,
                collection_id: options.collection_id,
                group_id: options.group_id,
                nsfw: options.nsfw,
                game_type: options
                    .game_type
                    .map(|key| {
                        serde_json::from_value(Value::String(key)).map_err(|_| "无效的游戏类型")
                    })
                    .transpose()?,
                order: options
                    .order
                    .map(|key| {
                        serde_json::from_value(Value::String(key))
                            .map_err(|_| "排序方向只能为 asc 或 desc")
                    })
                    .transpose()?,
                sort,
            };
            encode(list_games(db, query, limit, offset, filters).await?)
        }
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
            // 完整游戏供 GUI 更新缓存，CLI 只需核对成功 ID 和失败项。
            let result = service::insert_games_data(db, games).await?;
            Ok(json!({
                "total": result.total,
                "success": result.success,
                "failed": result.failed,
                "ids": result.ids,
                "errors": result.errors,
            }))
        }
        Request::GamesDelete { ids } => {
            validate_batch_size(&ids, false)?;
            service::require_games(db, &ids).await?;
            Ok(json!({"deleted": service::delete_games_data(db, ids).await?}))
        }
        Request::GameCollections { id } => {
            encode(service::get_game_collection_ids_data(db, id).await?)
        }
        Request::GameSetCollections { id, collection_ids } => {
            if collection_ids.len() > 100 {
                return Err("每次最多设置 100 个分类".into());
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
                encode(service::get_category_data(db, id, sort, order).await?)
            } else {
                encode(service::get_root_collection_data(db, sort, order).await?)
            }
        }
        Request::CollectionCreate { name, parent_id } => {
            validate_collection_name(&name)?;
            encode(service::create_collection_data(db, name, parent_id, 0, None).await?)
        }
        Request::CollectionRename { id, name } => {
            validate_collection_name(&name)?;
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
        Request::CollectionGames { id } => encode(service::get_collection_game_data(db, id).await?),
        Request::CollectionAdd { id, game_ids } => {
            validate_batch_size(&game_ids, false)?;
            service::add_collection_game_data(db, game_ids, vec![id]).await?;
            Ok(json!({"collection_id": id}))
        }
        Request::CollectionRemove { id, game_ids } => {
            validate_batch_size(&game_ids, false)?;
            let removed = service::remove_collection_game_data(db, game_ids, id).await?;
            Ok(json!({"collection_id": id, "removed": removed}))
        }
        Request::CollectionGet { id } => encode(
            service::get_collection_data(db, id)
                .await?
                .ok_or("合集不存在")?,
        ),
        Request::CollectionUpdate { id, updates } => {
            let updates = updates.as_object().ok_or("收藏更新必须是 JSON 对象")?;
            if updates.is_empty() {
                return Err("收藏更新不能为空".into());
            }
            for key in updates.keys() {
                if !matches!(key.as_str(), "name" | "parent_id" | "icon") {
                    return Err(format!("不支持修改收藏字段: {key}"));
                }
            }
            if let Some(icon) = updates.get("icon") {
                validate_text(icon, "icon", 1000)?;
            }
            let data = UpdateCollectionData {
                name: updates
                    .get("name")
                    .map(|value| {
                        let name = value.as_str().ok_or("name 必须是字符串")?;
                        validate_collection_name(name)?;
                        Ok::<_, String>(name.to_owned())
                    })
                    .transpose()?,
                parent_id: updates
                    .get("parent_id")
                    .map(|v| {
                        v.as_i64()
                            .and_then(|i| i32::try_from(i).ok())
                            .filter(|i| *i > 0)
                            .map(Some)
                            .ok_or("parent_id 必须为正整数")
                    })
                    .transpose()?,
                // 分组和分类暂未开放手动排序，CLI 与前端一样不更新此字段。
                sort_order: None,
                icon: updates.get("icon").map(|v| v.as_str().map(str::to_string)),
            };
            encode(service::update_collection_data(db, id, data).await?)
        }
        Request::CollectionDelete { id } => {
            let deleted = service::delete_collection_data(db, id).await?;
            if deleted == 0 {
                return Err("合集不存在".into());
            }
            Ok(json!({"deleted": deleted}))
        }
        Request::CollectionSetGames { id, game_ids } => {
            validate_batch_size(&game_ids, true)?;
            service::update_category_games_data(db, game_ids, id).await?;
            Ok(json!({"collection_id": id}))
        }
        Request::CollectionReorder { id, game_ids } => {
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

fn validate_collection_name(name: &str) -> Result<(), String> {
    if name.chars().count() > 200 {
        return Err("合集名称不能超过 200 字符".into());
    }
    Ok(())
}

fn validate_batch_size(game_ids: &[i32], allow_empty: bool) -> Result<(), String> {
    let maximum = if allow_empty { 10000 } else { 100 };
    if (!allow_empty && game_ids.is_empty()) || game_ids.len() > maximum {
        return Err(format!("游戏 ID 列表数量无效，最多允许 {maximum} 项"));
    }
    Ok(())
}

fn parse_game(value: Value) -> Result<InsertGameData, String> {
    let mut object = value
        .as_object()
        .cloned()
        .ok_or("新增游戏必须是 JSON 对象")?;
    // 仅用于离线组合时清理转译标签，不属于游戏入库字段。
    if object.get("id_type").and_then(Value::as_str) == Some("kun")
        && object.contains_key("sources")
    {
        object.remove("tag_origins");
        object.remove("tag_refs");
    }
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
                | "clear"
                | "le_launch"
                | "magpie"
                | "custom_data"
                | "sources"
        ) {
            if matches!(key.as_str(), "autosave" | "maxbackups") {
                return Err(format!("{key} 请在新增后使用 games update 设置"));
            }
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
    if value.get("sources").is_some() {
        let update = crate::metadata::lookup::draft_update(value)?;
        return Ok((update, None));
    }
    let mut object = value
        .as_object()
        .cloned()
        .ok_or("更新内容必须是 JSON 对象")?;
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
                | "tag_origins"
                | "tag_refs"
                | "upsert_sources"
                | "remove_sources"
        ) {
            return Err(format!("不支持修改字段: {key}"));
        }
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
                    "user_rating" if value.is_null() || value.is_number() => {}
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
    if patch.is_none() && !updates.has_changes() {
        return Err("更新内容不能为空".into());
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

fn validate_page(limit: u64, offset: u64) -> Result<(), String> {
    if !(1..=100).contains(&limit) || offset > 1_000_000 {
        return Err("每页应为 1 至 100 条，offset 不能超过 1000000".into());
    }
    Ok(())
}

async fn metadata(
    db: &DatabaseConnection,
    preferences: crate::metadata::service::Preferences,
    operation: reinacli::MetadataOperation,
) -> Result<Value, String> {
    use crate::metadata::lookup;
    use reinacli::MetadataOperation;
    let timeout = std::time::Duration::from_secs(90);
    tokio::time::timeout(timeout, async {
        match operation {
            MetadataOperation::Search {
                steam_app_id,
                source,
                query,
                limit,
                ..
            } => lookup::search(db, &preferences, &source, &query, limit, steam_app_id).await,
            MetadataOperation::Lookup {
                source,
                external_id,
            } => {
                crate::metadata::resolve::lookup(
                    db,
                    &preferences,
                    lookup::parse_source(&source)?,
                    &external_id,
                )
                .await
            }
            MetadataOperation::Get {
                source,
                external_id,
            } => lookup::detail(db, &preferences, &source, &external_id, false).await,
            MetadataOperation::Resolve { picks, expand } => {
                lookup::resolve_ids(db, &preferences, picks, expand).await
            }
        }
    })
    .await
    .map_err(|_| "元数据请求超时")?
    .map_err(|e| e.message)
}

pub(super) async fn restore(
    db: &DatabaseConnection,
    app: Option<&AppHandle>,
    path: std::path::PathBuf,
    confirm: bool,
) -> Result<crate::backup::database::ImportResult, String> {
    use crate::game::monitor;
    if !confirm {
        return Err("还原需要 --confirm".into());
    }
    let app = app.ok_or("主程序未就绪")?;
    let _window = crate::lifecycle::WINDOW_CREATION.lock().await;
    if !crate::lifecycle::is_headless(std::env::args_os())
        || app.get_webview_window("main").is_some()
    {
        return Err("请先退出图形界面，再通过 CLI 还原数据库".into());
    }
    if monitor::has_sessions() || app.state::<crate::install::TaskRuntimeState>().is_busy() {
        return Err("游戏或安装任务正在运行，无法还原数据库".into());
    }
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("7z") || e.eq_ignore_ascii_case("db"))
    {
        return Err("仅支持 .7z 或 .db 备份".into());
    }
    crate::backup::database::restore_library(&path, false, db).await
}
