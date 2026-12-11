use std::time::Duration;

use sea_orm::DatabaseConnection;
use serde_json::{Value, json};
use tauri::AppHandle;

use crate::metadata::commands::{Operation, Preferences, Reply, read_preferences, with_session};
use crate::metadata::{Error, Result, Source};

pub(super) async fn fetch(
    app: &AppHandle,
    db: &DatabaseConnection,
    operation: reinacli::MetadataOperation,
) -> Result<Value> {
    let preferences = read_preferences(app)?;
    tokio::time::timeout(Duration::from_secs(90), async {
        match operation {
            reinacli::MetadataOperation::Search { source, query, limit } => {
                let query = query.trim();
                if query.is_empty() {
                    return Err(Error::new("metadata_query_invalid", "搜索关键词不能为空"));
                }
                if !(1..=20).contains(&limit) {
                    return Err(Error::new("metadata_limit_invalid", "每源结果数须在 1 至 20 之间"));
                }
                let operation = Operation::Search { query: query.to_owned(), limit };
                if source == "mixed" {
                    return search_mixed(db, &preferences, operation, limit as usize).await;
                }
                let source = parse_source(&source)?;
                let result = with_session(db, source, operation, &preferences).await?;
                Ok(json!({ "candidates": candidates(source, result, limit as usize), "failed_sources": [] }))
            }
            reinacli::MetadataOperation::Get { source, external_id } => {
                let source = parse_source(&source)?;
                let operation = Operation::Get { external_id: external_id.trim().to_owned() };
                let Reply::Detail(mut draft) = with_session(db, source, operation, &preferences).await? else {
                    return Err(Error::not_found());
                };
                draft.sources.retain(|record| record.source == source || preferences.mixed_sources.contains(&record.source));
                serde_json::to_value(draft).map_err(|error| Error::parse(error.to_string()))
            }
            reinacli::MetadataOperation::Match { .. } => {
                Err(Error::new("metadata_operation_invalid", "匹配请求必须包含游戏写入上下文"))
            }
        }
    }).await.map_err(|_| Error::new("metadata_timeout", "元数据请求超时"))?
}

fn parse_source(source: &str) -> Result<Source> {
    serde_json::from_value(Value::String(source.to_owned()))
        .map_err(|_| Error::new("metadata_source_invalid", format!("无效的数据源：{source}")))
}

fn candidates(source: Source, reply: Reply, limit: usize) -> Vec<Value> {
    let Reply::Candidates(drafts) = reply else {
        return Vec::new();
    };
    drafts
        .into_iter()
        .filter_map(|draft| {
            let record = draft
                .sources
                .into_iter()
                .find(|record| record.source == source)?;
            let mut data = match record.data {
                Value::Object(data) => data,
                _ => return None,
            };
            data.retain(|key, value| {
                !value.is_null()
                    || !matches!(
                        (source, key.as_str()),
                        (Source::Vndb, "score" | "average_hours") | (Source::Erogamescape, "score")
                    )
            });
            let defaults = match source {
                Source::Dlsite | Source::Erogamescape => &["tags"][..],
                Source::Ymgal => &["aliases"],
                _ => &[],
            };
            for key in defaults {
                data.entry(*key).or_insert_with(|| json!([]));
            }
            data.insert("source".into(), json!(source));
            data.insert("external_id".into(), json!(record.external_id));
            Some(Value::Object(data))
        })
        .take(limit)
        .collect()
}

async fn search_mixed(
    db: &DatabaseConnection,
    preferences: &Preferences,
    operation: Operation,
    limit: usize,
) -> Result<Value> {
    let db = db.clone();
    let preferences = std::sync::Arc::new(preferences.clone());
    let mut tasks = tokio::task::JoinSet::new();
    for source in Source::ALL
        .into_iter()
        .filter(|source| preferences.mixed_sources.contains(source))
    {
        let (db, preferences, operation) = (db.clone(), preferences.clone(), operation.clone());
        tasks.spawn(async move {
            (
                source,
                with_session(&db, source, operation, &preferences).await,
            )
        });
    }
    let mut results = std::collections::HashMap::new();
    while let Some(result) = tasks.join_next().await {
        let (source, result) =
            result.map_err(|_| Error::new("mixed_sources_failed", "混合元数据查询失败"))?;
        let result = match result {
            Err(error)
                if error.code == "metadata_rate_limited"
                    || (source == Source::Bgm && error.status == Some(401)) =>
            {
                return Err(error);
            }
            result => result,
        };
        results.insert(source, result);
    }
    if !results.is_empty() && results.values().all(Result::is_err) {
        if results.values().all(|result| {
            result
                .as_ref()
                .is_err_and(|error| error.code == "metadata_not_found" || error.status == Some(404))
        }) {
            return Err(Error::not_found());
        }
        return Err(Error::new(
            "mixed_sources_failed",
            "已尝试的混合来源均未返回搜索结果",
        ));
    }
    let mut items = Vec::new();
    let mut failed = Vec::new();
    for source in Source::ALL {
        match results.remove(&source) {
            Some(Ok(result)) => items.extend(candidates(source, result, limit)),
            Some(Err(_)) => failed.push(source),
            None => {}
        }
    }
    Ok(json!({ "candidates": items, "failed_sources": failed }))
}
