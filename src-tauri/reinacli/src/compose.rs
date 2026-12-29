use crate::arguments::{SEARCH_SOURCES, read_json};
use reina_metadata::{Record, merge_detail, merge_sources, tags};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

pub fn compose(
    files: Vec<PathBuf>,
    picks: Vec<String>,
    update: bool,
    mixed: bool,
) -> Result<Value, String> {
    if files.len() >= SEARCH_SOURCES.len() || picks.len() >= SEARCH_SOURCES.len() {
        return Err("输入文件和选择数量不能超过支持的来源数".into());
    }
    if files.iter().filter(|p| p.as_os_str() == "-").count() > 1 {
        return Err("标准输入只能读取一次".into());
    }
    let mut inputs = files
        .into_iter()
        .map(read_json)
        .collect::<Result<Vec<_>, _>>()?;
    select(&mut inputs, &picks, update, mixed)
}

fn select(
    inputs: &mut [Value],
    picks: &[String],
    update: bool,
    mixed: bool,
) -> Result<Value, String> {
    if picks.is_empty() || (mixed && picks.len() < 2) {
        return Err("请选择来源，切换 Mixed 至少需要两个来源".into());
    }
    let mut records: Vec<Record<&str>> = Vec::new();
    let mut kun_input = None;
    for pick in picks {
        let (source, id) = pick
            .split_once(':')
            .filter(|(s, id)| SEARCH_SOURCES[1..].contains(s) && !id.trim().is_empty())
            .ok_or_else(|| format!("选择格式应为来源:作品ID，收到 {pick}"))?;
        if records.iter().any(|record| record.source == source) {
            return Err(format!("同一来源只能选一次: {source}"));
        }
        let mut hit = None;
        let mut detail = None;
        let mut requested_detail = false;
        for (index, input) in inputs.iter_mut().enumerate() {
            let batch = input.get("failed_sources").is_some() && input.get("data").is_some();
            let draft = batch || input.get("id_type").is_some();
            if draft && !batch && input["id_type"] != source {
                continue;
            }
            // 显式补查失败时，不回退到用户可能已否决的搜索结果。
            requested_detail |= draft
                && (!batch
                    || input["failed_sources"]
                        .as_array()
                        .is_some_and(|failed| failed.iter().any(|item| item == source)));
            let payload = if batch { &mut input["data"] } else { input };
            let rows = payload
                .get_mut(if draft { "sources" } else { "candidates" })
                .and_then(Value::as_array_mut)
                .ok_or("输入必须是 search 或 metadata get 的 JSON 输出")?;
            for row in rows.iter_mut().filter(|row| row["source"] == source) {
                if batch && row["data"].is_null() {
                    continue;
                }
                requested_detail |= draft;
                if row["external_id"] != id {
                    continue;
                }
                let selected = if draft { &mut detail } else { &mut hit };
                if selected.is_some() {
                    return Err(format!("输入中存在重复记录: {pick}"));
                }
                // 只移动已选主记录，关联 ID 和其他候选不能替换完整资料。
                let data = if draft {
                    if source == "kun" {
                        kun_input = Some(index);
                    }
                    row.get_mut("data").ok_or("主记录缺少 data")?.take()
                } else {
                    let fields = row.as_object_mut().ok_or("候选必须是对象")?;
                    fields.remove("source");
                    fields.remove("external_id");
                    fields.remove("steam_match");
                    row.take()
                };
                if data.as_object().is_none_or(|o| o.is_empty()) {
                    return Err(format!("来源资料为空: {pick}"));
                }
                *selected = Some(data);
            }
        }
        let record = |data| Record {
            source,
            external_id: id.into(),
            data,
        };
        records.push(match (hit, detail) {
            (Some(base), Some(data)) => {
                let mut detail = record(data);
                merge_detail(base, &mut detail, &"kun");
                detail
            }
            (None, Some(data)) => record(data),
            (Some(data), None) if !requested_detail => {
                if !matches!(source, "bgm" | "vndb") {
                    return Err(format!("{pick} 需要先用 metadata get 获取详情"));
                }
                record(data)
            }
            _ => return Err(format!("未找到选定的主记录: {pick}")),
        });
    }
    let mut records = merge_sources(records, &SEARCH_SOURCES[1..]);
    let mut result = json!({});
    if let Some(input) = kun_input.map(|i| &inputs[i])
        && let Some(origins) = input.get("tag_origins")
    {
        let origins = Vec::deserialize(origins).map_err(|e| format!("标签来源无效: {e}"))?;
        let refs = Vec::deserialize(input.get("tag_refs").unwrap_or(&input["sources"]))
            .map_err(|e| format!("关联来源无效: {e}"))?;
        tags::clean(&mut records, &"kun", &origins, &refs);
        if update {
            result["tag_origins"] = json!(origins);
            result["tag_refs"] =
                json!(refs.iter().filter(|r| r.data.is_null()).collect::<Vec<_>>());
        }
    }
    if !update || mixed {
        result["id_type"] = if records.len() == 1 {
            json!(records[0].source)
        } else {
            json!("mixed")
        };
    }
    result[if update { "upsert_sources" } else { "sources" }] =
        serde_json::to_value(records).map_err(|e| e.to_string())?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_supersedes_partial_hit_but_never_changes_the_chosen_id() {
        let hit = json!({"candidates":[{"source":"hikarinagi","external_id":"86","name":"候选","image":"封面","score":8,"steam_match":"exact"}]});
        let detail = json!({"id_type":"hikarinagi","sources":[{"source":"hikarinagi","external_id":"86","data":{"name":"详情","score":null}}]});
        let pick = ["hikarinagi:86".into()];
        assert!(select(&mut [hit.clone()], &pick, false, false).is_err());
        let result = select(&mut [hit, detail.clone()], &pick, false, false).unwrap();
        assert_eq!(
            result["sources"][0]["data"],
            json!({"name":"详情","image":"封面","score":null})
        );
        assert!(select(&mut [detail], &["hikarinagi:87".into()], true, false).is_err());
    }

    #[test]
    fn reselecting_a_subset_recomputes_tags_and_never_promotes_a_reference() {
        let batch = json!({
            "data":{"id_type":"mixed","sources":[
                {"source":"kun","external_id":"86","data":{"name":"作品","tags":["原生"]}},
                {"source":"bgm","external_id":"13","data":{"name":"游戏"}},
                {"source":"vndb","external_id":"v4","data":null}
            ]},
            "failed_sources":["vndb"],
            "tag_origins":[{"source":"bgm","name":"转译"},{"source":null,"name":"原生"}],
            "tag_refs":[{"source":"bgm","external_id":"13","data":null}]
        });
        let picks = ["kun:86".into(), "bgm:13".into(), "vndb:v4".into()];
        let kun_hit =
            json!({"candidates":[{"source":"kun","external_id":"86","summary":"搜索摘要"}]});
        let one = select(&mut [batch.clone(), kun_hit], &picks[..1], false, false).unwrap();
        assert!(one.get("tag_origins").is_none());
        let patch = select(&mut [batch.clone()], &picks[..1], true, false).unwrap();
        assert_eq!(patch["tag_refs"], batch["tag_refs"]);
        assert_eq!(patch["tag_origins"], batch["tag_origins"]);
        assert!(one["sources"][0]["data"].get("summary").is_none());
        assert_eq!(one["sources"][0]["data"]["tags"], json!(["转译", "原生"]));
        let two = select(&mut [batch.clone()], &picks[..2], false, false).unwrap();
        assert_eq!(two["sources"][0]["source"], "bgm");
        assert_eq!(two["sources"][1]["data"]["tags"], json!(["原生"]));
        let hit = json!({"candidates":[{"source":"vndb","external_id":"v4","name":"候选"}]});
        assert!(select(&mut [batch, hit], &picks, false, false).is_err());
    }

    #[test]
    fn preserves_provider_fields_and_ignores_linked_ids() {
        let hits = json!({"candidates":[{"source":"vndb","external_id":"v40","name":"外传"},
            {"source":"vndb","external_id":"v4","summary":"甲\n乙🎮","tags":["A","B"],"private":{"x":null}}]});
        let draft = json!({"id_type":"kun","sources":[{"source":"vndb","external_id":"v4","data":null},
            {"source":"kun","external_id":"86","data":{"name":"本篇"}}]});
        let picks = ["vndb:v4".into(), "kun:86".into()];
        let result = select(&mut [hits.clone(), draft.clone()], &picks, false, false).unwrap();
        assert_eq!(result["id_type"], "mixed");
        assert_eq!(
            result["sources"][0]["data"],
            json!({"summary":"甲\n乙🎮","tags":["A","B"],"private":{"x":null}})
        );
        assert_eq!(result["sources"][1], draft["sources"][1]);
        let patch = select(&mut [hits.clone(), draft.clone()], &picks, true, false).unwrap();
        assert_eq!(patch, json!({"upsert_sources":result["sources"]}));
        assert!(select(&mut [draft], &picks, true, false).is_err());
        assert!(select(&mut [hits.clone(), hits], &picks[..1], false, false).is_err());
    }
}
