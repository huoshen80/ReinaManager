use reinacli::{MetadataOperation, Request, Response};
use serde_json::Value;
use std::io::IsTerminal;

// Windows 管道可能按本地代码页解码。JSON 转义兼容旧终端，解析后仍是原始 Unicode。
pub fn json_text(text: String, terminal: bool) -> String {
    if !cfg!(windows) || terminal || text.is_ascii() {
        return text;
    }
    use std::fmt::Write;
    let mut output = String::with_capacity(text.len());
    for unit in text.encode_utf16() {
        if unit < 128 {
            output.push(unit as u8 as char);
        } else {
            write!(output, "\\u{unit:04x}").unwrap();
        }
    }
    output
}

pub fn error(json: bool, code: &str, message: &str) -> String {
    if json {
        json_text(
            serde_json::to_string(&Response::error(code, message)).expect("错误可序列化"),
            std::io::stderr().is_terminal(),
        )
    } else {
        format!("错误 [{code}]: {}", text(&Value::String(message.into())))
    }
}

pub fn formatter(request: &Request) -> fn(&Value) -> String {
    match request {
        Request::GamesRunning => |data| {
            table(
                data,
                "游戏 ID    开始时间戳    活跃秒数    计时模式",
                &[
                    "game_id",
                    "start_time",
                    "total_seconds",
                    "time_tracking_mode",
                ],
            )
        },
        Request::GameLaunch { .. }
        | Request::GameStop { .. }
        | Request::DatabaseBackup
        | Request::DatabaseRestore { .. } => details,
        Request::AppStatus | Request::AppQuit => details,
        Request::Ping => |data| {
            format!(
                "已连接 {} {}",
                text(&data["application"]),
                text(&data["version"])
            )
        },
        Request::Metadata { operation, .. } => match operation {
            MetadataOperation::Search { .. } => metadata_search,
            MetadataOperation::Get { .. } | MetadataOperation::Resolve { .. } => details,
        },
        Request::GamesList { .. } => games,
        Request::StatsSummary => |data| {
            format!(
                "累计游玩 {} 分钟\n{}",
                text(&data["total_playtime"]),
                table(
                    &data["games"],
                    "游戏 ID    分钟    会话数    最近游玩（Unix 秒）",
                    &["game_id", "total_time", "session_count", "last_played"]
                )
            )
        },
        Request::StatsGame { .. } => |data| {
            if data.is_null() {
                "暂无游玩统计".into()
            } else {
                format!(
                    "游戏 {}  累计 {} 分钟  共 {} 次会话  最近游玩（Unix 秒） {}",
                    text(&data["game_id"]),
                    text(&data["total_time"]),
                    text(&data["session_count"]),
                    text(&data["last_played"])
                )
            }
        },
        Request::StatsSessions { .. } | Request::StatsRecent { .. } => |data| {
            table(
                data,
                "会话 ID    游戏 ID    日期    分钟    开始时间（Unix 秒）",
                &["session_id", "game_id", "date", "duration", "start_time"],
            )
        },
        Request::StatsDistribution { .. } => |data| {
            format!(
                "按会话开始时段统计（分钟）\n小时（0 至 23） {}\n星期（日至六） {}",
                text(&data["hourly"]),
                text(&data["weekdays"])
            )
        },
        Request::StatsAddSession { .. } => |data| {
            format!(
                "已为游戏 {} 补录会话 {}",
                text(&data["game_id"]),
                text(&data["session_id"])
            )
        },
        Request::StatsDeleteSession { .. } => |data| {
            format!(
                "已删除游戏 {} 的会话 {}",
                text(&data["game_id"]),
                text(&data["session_id"])
            )
        },
        Request::Scan { .. } => |data| {
            table(
                data,
                "游戏名    目录    可执行文件",
                &["name", "path", "executables"],
            )
        },
        Request::Steam { .. } => |data| {
            let mut result = table(
                &data["targets"],
                "Steam 启动 ID    游戏名    目录    可执行文件",
                &["steam_launch_id", "name", "localpath", "executable"],
            );
            if data["warnings"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
            {
                result.push_str(&format!("\n警告  {}", text(&data["warnings"])));
            }
            result
        },
        Request::Savedata { .. } => |data| {
            format!(
                "共 {} 份存档备份\n{}",
                text(&data["count"]),
                table(
                    &data["records"],
                    "格式版本    备份时间    字节数    文件",
                    &["format_version", "backup_time", "file_size", "file"]
                )
            )
        },
        Request::GamesBindings { .. } => |data| {
            let mut lines = vec![format!("{:<38}来源作品 ID", "游戏 ID")];
            for pair in data.as_array().into_iter().flatten() {
                lines.push(format!("{}    {}", text(&pair[0]), text(&pair[1])));
            }
            lines.push(format!("共 {} 项", lines.len() - 1));
            lines.join("\n")
        },
        Request::GameGet { .. } => details,
        Request::GameUpdate { .. } => |data| format!("已更新游戏，ID: {}", text(&data["id"])),
        Request::GameCreate { .. } => |data| format!("已创建游戏，ID: {}", text(&data["id"])),
        Request::GamesImport { .. } => |data| {
            let mut lines = vec![format!(
                "新增完成：共 {}，成功 {}，失败 {}",
                text(&data["total"]),
                text(&data["success"]),
                text(&data["failed"]),
            )];
            if data["ids"].as_array().is_some_and(|ids| !ids.is_empty()) {
                lines.push(format!("新增 ID：{}", text(&data["ids"])));
            }
            for error in data["errors"].as_array().into_iter().flatten() {
                lines.push(format!(
                    "[{}] {}",
                    text(&error["index"]),
                    text(&error["message"])
                ));
            }
            lines.join("\n")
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

fn table(data: &Value, header: &str, keys: &[&str]) -> String {
    let mut lines = vec![header.to_owned()];
    for row in data.as_array().into_iter().flatten() {
        lines.push(
            keys.iter()
                .map(|key| text(&row[*key]))
                .collect::<Vec<_>>()
                .join("    "),
        );
    }
    if lines.len() == 1 {
        lines.push("暂无记录".into());
    }
    lines.join("\n")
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
    let mut lines = vec![format!("{:<38}状态  名称", "ID")];
    for item in items {
        let status = match item["clear"].as_i64() {
            Some(2) => "✓",
            Some(3) => "▶",
            Some(4) => "○",
            Some(5) => "✗",
            _ => " ",
        };
        lines.push(format!(
            "{}  {status}     {}",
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
    let mut lines = vec![format!("{:<38}游戏数    名称", "ID")];
    for item in items {
        lines.push(format!(
            "{}  {:<10}{}",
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

    #[cfg(windows)]
    #[test]
    fn redirected_json_survives_legacy_code_pages() {
        let data = json!({"名称":"日本語🎮\n\\u1234"});
        let text = json_text(data.to_string(), false);
        assert!(text.is_ascii());
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), data);
        assert_eq!(json_text(data.to_string(), true), data.to_string());
    }

    #[test]
    fn import_summary_keeps_zero_based_failure_indices() {
        let format = formatter(&Request::GamesImport { games: json!([]) });
        let summary = format(&json!({
            "total": 3, "success": 2, "failed": 1, "ids": ["01900000-0000-7000-8000-000000000012", "01900000-0000-7000-8000-000000000013"],
            "errors": [{"index": 0, "message": "缺少 ID"}]
        }));
        assert_eq!(
            summary,
            "新增完成：共 3，成功 2，失败 1\n新增 ID：01900000-0000-7000-8000-000000000012、01900000-0000-7000-8000-000000000013\n[0] 缺少 ID"
        );
    }

    #[test]
    fn unmarked_games_have_no_status_and_all_results_have_no_paging_footer() {
        let result = games(&json!({"items": [
            {"id":"01900000-0000-7000-8000-000000000001","name":"默认游戏","clear":1},
            {"id":"01900000-0000-7000-8000-000000000002","name":"无状态游戏","clear":null},
            {"id":"01900000-0000-7000-8000-000000000003","name":"已玩游戏","clear":2},
            {"id":"01900000-0000-7000-8000-000000000004","name":"搁置游戏","clear":4},
            {"id":"01900000-0000-7000-8000-000000000005","name":"弃坑游戏","clear":5}
        ],"total":5,"limit":0,"offset":0,"next_offset":null}));
        assert!(result.contains("1        默认游戏"));
        assert!(result.contains("2        无状态游戏"));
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
            &json!({"items": [{"id":"01900000-0000-7000-8000-000000000007", "name": "中文\n游戏\u{1b}[31m", "clear": 3}], "total": 2, "offset": 0, "next_offset": 1}),
        );
        assert!(
            result.contains("01900000-0000-7000-8000-000000000007  ▶     中文\\n游戏\\u{1b}[31m")
        );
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
