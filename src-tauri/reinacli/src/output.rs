use reinacli::{MetadataOperation, Request, Response};
use serde_json::Value;

pub fn guide(json: bool) -> String {
    let guide = include_str!("guide.md").trim_end();
    if json {
        serde_json::json!({ "guide": guide }).to_string()
    } else {
        guide.into()
    }
}

pub fn error(json: bool, code: &str, message: &str) -> String {
    if json {
        serde_json::to_string(&Response::error(code, message)).expect("错误可序列化")
    } else {
        format!("错误 [{code}]: {}", text(&Value::String(message.into())))
    }
}

pub fn formatter(request: &Request) -> fn(&Value) -> String {
    match request {
        Request::Ping => |data| {
            format!(
                "已连接 {} {}",
                text(&data["application"]),
                text(&data["version"])
            )
        },
        Request::Metadata { operation } => match operation {
            MetadataOperation::Search { .. } => metadata_search,
            MetadataOperation::Get { .. } => details,
            MetadataOperation::Match { .. } => {
                |data| format!("已匹配游戏，ID: {}", text(&data["id"]))
            }
        },
        Request::GamesList { .. } => games,
        Request::GameGet { .. } => details,
        Request::GameUpdate { .. } => |data| format!("已更新游戏，ID: {}", text(&data["id"])),
        Request::GameCreate { .. } => |data| format!("已创建游戏，ID: {}", text(&data["id"])),
        Request::GamesImport { .. } => |data| {
            format!(
                "新增完成：成功 {}，失败 {}\n{}",
                text(&data["success"]),
                text(&data["failed"]),
                details(data)
            )
        },
        Request::GamesDelete { .. } => {
            |data| format!("已删除 {} 款游戏记录", text(&data["deleted"]))
        }
        Request::GameCollections { .. } | Request::CollectionGet { .. } => details,
        Request::GameSetCollections { .. } => {
            |data| format!("已更新游戏 {} 的所属分类", text(&data["game_id"]))
        }
        Request::CollectionUpdate { .. } => |data| {
            format!(
                "已更新收藏 {}，ID: {}",
                text(&data["name"]),
                text(&data["id"])
            )
        },
        Request::CollectionDelete { .. } => |data| {
            format!(
                "已删除 {} 个分组或分类（含下属关联）",
                text(&data["deleted"])
            )
        },
        Request::CollectionSetGames { .. } => {
            |data| format!("已替换分类 {} 的全部成员", text(&data["collection_id"]))
        }
        Request::CollectionReorder { .. } => {
            |data| format!("已保存分类 {} 的游戏顺序", text(&data["collection_id"]))
        }
        Request::CollectionsList { .. } => collections,
        Request::CollectionCreate { .. } => {
            |data| format!("已创建 {}，ID: {}", text(&data["name"]), text(&data["id"]))
        }
        Request::CollectionRename { .. } => |data| {
            format!(
                "已重命名为 {}，ID: {}",
                text(&data["name"]),
                text(&data["id"])
            )
        },
        Request::CollectionGames { .. } => |data| {
            let ids = data.as_array().map(Vec::as_slice).unwrap_or_default();
            if ids.is_empty() {
                return "分类中暂无游戏".into();
            }
            format!(
                "游戏 ID\n{}\n共 {} 款游戏",
                ids.iter().map(text).collect::<Vec<_>>().join("\n"),
                ids.len()
            )
        },
        Request::CollectionAdd { .. } => {
            |data| format!("已将游戏加入分类 {}", text(&data["collection_id"]))
        }
        Request::CollectionRemove { .. } => |data| {
            format!(
                "已从分类 {} 移除 {} 款游戏",
                text(&data["collection_id"]),
                text(&data["removed"])
            )
        },
    }
}

fn metadata_search(data: &Value) -> String {
    let mut lines = vec!["来源          作品 ID       名称".to_string()];
    for item in data["candidates"].as_array().into_iter().flatten() {
        let name = item
            .get("name_cn")
            .filter(|value| value.as_str().is_some_and(|name| !name.is_empty()))
            .unwrap_or(&item["name"]);
        lines.push(format!(
            "{:<13} {:<13} {}",
            text(&item["source"]),
            text(&item["external_id"]),
            text(name),
        ));
    }
    if lines.len() == 1 {
        lines.push("暂无匹配候选".into());
    }
    if let Some(failures) = data["failed_sources"].as_array()
        && !failures.is_empty()
    {
        lines.push(format!(
            "查询失败的来源：{}",
            failures.iter().map(text).collect::<Vec<_>>().join("、")
        ));
    }
    lines.join("\n")
}

fn games(data: &Value) -> String {
    let items = data["items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut lines = vec!["ID        状态  名称".to_string()];
    for item in items {
        let status = match item["clear"].as_i64() {
            Some(2) => "✓",
            Some(3) => "▶",
            Some(4) => "○",
            Some(5) => "✗",
            _ => " ",
        };
        lines.push(format!(
            "{:<10}{status}     {}",
            text(&item["id"]),
            text(&item["name"])
        ));
    }
    if items.is_empty() {
        lines.push("暂无匹配游戏".into());
    }
    if data["limit"].as_u64() == Some(0) {
        lines.push(format!("共 {} 款", items.len()));
    } else {
        lines.push(format!(
            "本页 {} 款，共 {} 款，offset: {}",
            items.len(),
            text(&data["total"]),
            text(&data["offset"])
        ));
    }
    if !data["next_offset"].is_null() {
        lines.push(format!(
            "下一页：沿用查询条件，并使用 --offset {}",
            text(&data["next_offset"])
        ));
    }
    lines.push("状态：✓=玩过  ▶=在玩  ○=搁置  ✗=弃坑".into());
    lines.join("\n")
}

fn collections(data: &Value) -> String {
    let items = data.as_array().map(Vec::as_slice).unwrap_or_default();
    if items.is_empty() {
        return "暂无分组或分类".into();
    }
    let mut lines = vec!["ID        游戏数    名称".to_string()];
    for item in items {
        lines.push(format!(
            "{:<10}{:<10}{}",
            text(&item["id"]),
            text(&item["game_count"]),
            text(&item["name"])
        ));
    }
    lines.push(format!("共 {} 项", items.len()));
    lines.join("\n")
}

fn details(data: &Value) -> String {
    fn fields(value: &Value, indent: usize, lines: &mut Vec<String>) {
        match value {
            Value::Object(object) if !object.is_empty() => {
                for (key, value) in object {
                    let key = text(&Value::String(key.clone()));
                    if value.is_object()
                        || value.as_array().is_some_and(|items| {
                            items.iter().any(|item| item.is_object() || item.is_array())
                        })
                    {
                        lines.push(format!("{}{key}:", " ".repeat(indent)));
                        fields(value, indent + 2, lines);
                    } else {
                        lines.push(format!("{}{key}: {}", " ".repeat(indent), text(value)));
                    }
                }
            }
            Value::Array(items) if !items.is_empty() => {
                for (index, item) in items.iter().enumerate() {
                    lines.push(format!("{}[{}]", " ".repeat(indent), index + 1));
                    fields(item, indent + 2, lines);
                }
            }
            _ => lines.push(format!("{}{}", " ".repeat(indent), text(value))),
        }
    }
    let mut lines = Vec::new();
    fields(data, 0, &mut lines);
    lines.join("\n")
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => "—".into(),
        // 元数据不能通过控制字符改变终端状态或伪造额外列表行。
        Value::String(value) => value
            .chars()
            .flat_map(|c| {
                if c.is_control() {
                    c.escape_default().collect::<Vec<_>>()
                } else {
                    vec![c]
                }
            })
            .collect(),
        Value::Array(items) if items.is_empty() => "（空）".into(),
        Value::Array(items) => items.iter().map(text).collect::<Vec<_>>().join("、"),
        Value::Object(object) if object.is_empty() => "（空）".into(),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agent_guide_has_the_same_content_in_text_and_json() {
        let text = guide(false);
        let machine: Value = serde_json::from_str(&guide(true)).unwrap();
        assert_eq!(machine["guide"], text);
        assert!(text.contains("reinacli search --source vndb --id <external-id> --json"));
        assert!(text.contains("reinacli metadata match <game-id>"));
    }

    #[test]
    fn unmarked_games_have_no_status_and_all_results_have_no_paging_footer() {
        let result = games(&json!({"items": [
            {"id":1,"name":"默认游戏","clear":1},
            {"id":2,"name":"无状态游戏","clear":null},
            {"id":3,"name":"已玩游戏","clear":2},
            {"id":4,"name":"搁置游戏","clear":4},
            {"id":5,"name":"弃坑游戏","clear":5}
        ],"total":5,"limit":0,"offset":0,"next_offset":null}));
        assert!(result.contains("1               默认游戏"));
        assert!(result.contains("2               无状态游戏"));
        assert!(result.contains("✓     已玩游戏"));
        assert!(result.contains("○     搁置游戏"));
        assert!(result.contains("✗     弃坑游戏"));
        assert!(result.contains("共 5 款"));
        assert!(!result.contains("offset"));
        assert!(!result.contains("想玩"));
        assert!(result.contains("✓=玩过  ▶=在玩  ○=搁置  ✗=弃坑"));
    }

    #[test]
    fn catalog_preserves_names_status_and_pagination_without_terminal_controls() {
        let result = games(
            &json!({"items": [{"id": 7, "name": "中文\n游戏\u{1b}[31m", "clear": 3}], "total": 2, "offset": 0, "next_offset": 1}),
        );
        assert!(result.contains("7         ▶     中文\\n游戏\\u{1b}[31m"));
        assert!(!result.contains('\u{1b}'));
        assert!(result.contains("本页 1 款，共 2 款"));
        assert!(result.contains("--offset 1"));
        let empty = games(&json!({"items": [], "total": 0, "offset": 0, "next_offset": null}));
        assert!(empty.contains("暂无匹配游戏"));
        assert!(!empty.contains("下一页"));
    }

    #[test]
    fn details_retain_nested_source_data_and_errors_preserve_machine_contract() {
        let result = details(
            &json!({"sources": [{"source": "bgm", "data": {"name": "作品"}}], "custom_data": null}),
        );
        assert!(result.contains("source: bgm"));
        assert!(result.contains("name: 作品"));
        assert!(result.contains("custom_data: —"));
        let machine: Value =
            serde_json::from_str(&error(true, "client_error", "读取失败\n详情")).unwrap();
        assert_eq!(
            machine,
            json!({"status":"error", "code":"client_error", "message":"读取失败\n详情"})
        );
        assert_eq!(
            error(false, "client_error", "读取失败"),
            "错误 [client_error]: 读取失败"
        );
    }
}
