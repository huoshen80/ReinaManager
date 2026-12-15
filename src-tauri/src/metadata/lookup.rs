use super::provider::Source;
use super::service::{Operation, Preferences, Reply, with_session};
use super::transport::{Error, Result};
use crate::database::dto::{UpdateGameData, UpsertGameSourceData};
use sea_orm::DatabaseConnection;
use serde_json::{Value, json};

pub(crate) async fn search(
    db: &DatabaseConnection,
    preferences: &Preferences,
    source: &str,
    query: &str,
    limit: u32,
) -> Result<Value> {
    let query = query.trim();
    if query.is_empty() || query.chars().count() > 256 || query.contains('\0') {
        return Err(Error::new(
            "metadata_query_invalid",
            "搜索关键词须为 1 至 256 个字符",
        ));
    }
    if !(1..=20).contains(&limit) {
        return Err(Error::new(
            "metadata_limit_invalid",
            "每源结果数须在 1 至 20 之间",
        ));
    }
    let operation = Operation::Search {
        query: query.to_owned(),
        limit,
    };
    if source == "mixed" {
        return search_mixed(db, preferences, operation, limit as usize).await;
    }
    let source = parse_source(source)?;
    let reply = with_session(db, source, operation, preferences).await?;
    Ok(json!({"candidates":candidates(source,reply,limit as usize),"failed_sources":[]}))
}

pub(crate) async fn detail(
    db: &DatabaseConnection,
    preferences: &Preferences,
    source: &str,
    id: &str,
) -> Result<super::provider::Draft> {
    let source = parse_source(source)?;
    let id = id.trim();
    if id.is_empty() || id.len() > 256 {
        return Err(Error::invalid_id());
    }
    let operation = Operation::Get {
        external_id: id.to_owned(),
    };
    let Reply::Detail(mut draft) = with_session(db, source, operation, preferences).await? else {
        return Err(Error::not_found());
    };
    draft.sources.retain(|record| {
        record.source == source || preferences.mixed_sources.contains(&record.source)
    });
    Ok(draft)
}

/// 只采用明确选择的完整来源，不让关联身份覆盖其他来源或用户资料。
pub(crate) fn draft_update(value: Value) -> std::result::Result<UpdateGameData, String> {
    let source = value["id_type"]
        .as_str()
        .ok_or("元数据草稿缺少 id_type")?
        .to_owned();
    let draft: super::provider::Draft =
        serde_json::from_value(value).map_err(|e| format!("元数据草稿格式无效: {e}"))?;
    let mut records = draft
        .sources
        .into_iter()
        .filter(|record| record.source == draft.id_type || !record.data.is_null());
    let record = records.next().ok_or("元数据草稿缺少主来源")?;
    if record.source != draft.id_type
        || records.next().is_some()
        || record.external_id.trim().is_empty()
        || record.data.as_object().is_none_or(|data| data.is_empty())
    {
        return Err("元数据草稿需要唯一且完整的主来源".into());
    }
    Ok(UpdateGameData {
        id_type: Some(source.clone()),
        upsert_sources: Some(vec![UpsertGameSourceData {
            source,
            external_id: Some(record.external_id),
            data: Some(record.data),
        }]),
        ..Default::default()
    })
}

pub(crate) fn parse_source(source: &str) -> Result<Source> {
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
        // 保留其他来源的可用候选，单源失败通过 failed_sources 报告。
        results.insert(source, result);
    }
    collect_mixed(results, limit)
}

fn collect_mixed(
    mut results: std::collections::HashMap<Source, Result<Reply>>,
    limit: usize,
) -> Result<Value> {
    if results.is_empty() {
        return Err(Error::new("metadata_source_invalid", "未启用任何混合来源"));
    }
    if results.values().all(Result::is_err) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repository::games_repository::{
        GamesRepository,
        tests::{insert_data, setup_database},
    };
    use crate::metadata::provider::Draft;

    #[test]
    fn partial_search_keeps_candidates_and_reports_unavailable_sources() {
        let drafts =
            ["v4", "v5"].map(|id| Draft::new(Source::Vndb, id.into(), serde_json::Map::new()));
        let results = std::collections::HashMap::from([
            (Source::Vndb, Ok(Reply::Candidates(drafts.into()))),
            (
                Source::Bgm,
                Err(Error::new("metadata_rate_limited", "限流")),
            ),
        ]);
        let result = collect_mixed(results, 1).unwrap();
        assert_eq!(
            result,
            json!({"candidates":[{"source":"vndb","external_id":"v4"}],"failed_sources":["bgm"]})
        );
    }

    #[tokio::test]
    async fn draft_only_updates_the_selected_source_and_uses_shared_display() {
        let db = setup_database().await;
        let mut game = insert_data(
            "custom",
            Some(crate::entity::custom_data::CustomData {
                name: Some("备注".into()),
                ..Default::default()
            }),
            vec![UpsertGameSourceData {
                source: "bgm".into(),
                external_id: Some("8".into()),
                data: Some(json!({"name":"保留"})),
            }],
        );
        game.localpath = Some("C:/Games/Example".into());
        let original = GamesRepository::insert(&db, game).await.unwrap();
        let mut draft = Draft::new(
            Source::Vndb,
            "v4".into(),
            serde_json::Map::from_iter([("name".into(), json!("作品"))]),
        );
        draft.associate(Source::Bgm, "9".into());
        let update = draft_update(json!(draft)).unwrap();
        let saved = crate::database::service::update_game_data(&db, original.id, update)
            .await
            .unwrap();
        assert_eq!(saved.localpath, original.localpath);
        assert_eq!(saved.custom_data, original.custom_data);
        assert_eq!(saved.id_type, "vndb");
        assert_eq!(saved.display.name.as_deref(), Some("作品"));
        assert_eq!(saved.sources.len(), 2);
        let bgm = saved.sources.iter().find(|r| r.source == "bgm").unwrap();
        assert_eq!(bgm.external_id.as_deref(), Some("8"));
        assert_eq!(bgm.data, Some(json!({"name":"保留"})));
        let mut empty = Draft::new(Source::Bgm, "1".into(), serde_json::Map::new());
        empty.associate(Source::Vndb, "v6".into());
        assert!(draft_update(json!(empty)).is_err());
    }
}
