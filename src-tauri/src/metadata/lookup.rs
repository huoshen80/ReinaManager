use super::provider::Source;
use super::resolve::{self, Policy};
use super::service::Preferences;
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
    steam_app_id: Option<u32>,
) -> Result<Value> {
    let sources = if source == "mixed" {
        preferences.mixed_sources.clone()
    } else {
        vec![parse_source(source)?]
    };
    let matches = resolve::search(
        db,
        preferences,
        query,
        limit,
        &sources,
        steam_app_id,
        Policy::Cli,
    )
    .await?;
    Ok(candidates(matches, limit as usize))
}

pub(crate) async fn resolve_ids(
    db: &DatabaseConnection,
    preferences: &Preferences,
    picks: Vec<String>,
    expand: bool,
) -> Result<Value> {
    if picks.is_empty() || picks.len() > Source::ALL.len() || (expand && picks.len() != 1) {
        return Err(Error::invalid_id());
    }
    let mut ids = std::collections::HashMap::new();
    for pick in picks {
        let (source, id) = pick.split_once(':').ok_or_else(Error::invalid_id)?;
        let key = parse_source(source)?;
        if expand {
            return detail(db, preferences, source, id, true).await;
        }
        if ids.insert(key, id.to_owned()).is_some() {
            return Err(Error::new(
                "metadata_source_invalid",
                "同一来源只能选择一个 ID",
            ));
        }
    }
    resolve::by_ids(db, preferences, ids, true).await
}

pub(crate) async fn detail(
    db: &DatabaseConnection,
    preferences: &Preferences,
    source: &str,
    id: &str,
    expand: bool,
) -> Result<Value> {
    let source = parse_source(source)?;
    let mut draft = resolve::detail(db, preferences, source, id.into()).await?;
    if expand {
        return resolve::complete(
            db,
            preferences,
            draft,
            &preferences.mixed_sources,
            true,
            true,
        )
        .await;
    }
    // 未启用的关联不进入候选，但仍需用其 ID 区分库中已保留的其他版本。
    let refs = if !draft.tag_origins.is_empty() {
        Some(json!(
            draft
                .sources
                .iter()
                .filter(|r| r.data.is_null())
                .collect::<Vec<_>>()
        ))
    } else {
        None
    };
    draft.sources.retain(|record| {
        record.source == source || preferences.mixed_sources.contains(&record.source)
    });
    let mut result = resolve::with_tag_origins(draft)?;
    if let Some(refs) = refs {
        result["tag_refs"] = refs;
    }
    Ok(result)
}

/// 只采用明确选择的完整来源，不让关联身份覆盖其他来源或用户资料。
pub(crate) fn draft_update(mut value: Value) -> std::result::Result<UpdateGameData, String> {
    let source = value["id_type"]
        .as_str()
        .ok_or("元数据草稿缺少 id_type")?
        .to_owned();
    let mut update = UpdateGameData::default();
    if source == "kun"
        && let Some(origins) = value.get("tag_origins")
    {
        update.tag_origins = serde::Deserialize::deserialize(origins).map_err(|e| e.to_string())?;
        let refs = value.as_object_mut().and_then(|o| o.remove("tag_refs"));
        update.tag_refs =
            serde::Deserialize::deserialize(refs.as_ref().unwrap_or(&value["sources"]))
                .map_err(|e| e.to_string())?;
        update.tag_refs.retain(|r| r.data.is_null());
    }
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
        ..update
    })
}

pub(crate) fn parse_source(source: &str) -> Result<Source> {
    serde_json::from_value(Value::String(source.to_owned()))
        .map_err(|_| Error::new("metadata_source_invalid", format!("无效的数据源：{source}")))
}

fn candidates(matches: resolve::Matches, limit: usize) -> Value {
    let mut counts = std::collections::HashMap::new();
    let items: Vec<_> = matches
        .drafts
        .into_iter()
        .filter_map(|draft| {
            let source = draft.id_type;
            let count = counts.entry(source).or_insert(0);
            if draft.steam_match.is_none() && *count >= limit {
                return None;
            }
            *count += 1;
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
            if let Some(kind) = draft.steam_match {
                data.insert("steam_match".into(), json!(kind));
            }
            data.insert("source".into(), json!(source));
            data.insert("external_id".into(), json!(record.external_id));
            Some(Value::Object(data))
        })
        .collect();
    json!({"candidates":items,"failed_sources":matches.failed_sources})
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
    fn steam_ambiguity_survives_the_title_limit() {
        let drafts = ["1400", "1401"].map(|id| {
            let mut draft = Draft::new(Source::Hikarinagi, id.into(), serde_json::Map::new());
            draft.steam_match = Some(crate::metadata::provider::SteamMatch::Candidate);
            draft
        });
        let result = candidates(
            resolve::Matches {
                drafts: drafts.into(),
                ..Default::default()
            },
            1,
        );
        assert_eq!(result["candidates"][1]["external_id"], "1401");
        assert_eq!(result["candidates"][0]["steam_match"], "candidate");
    }

    #[test]
    fn partial_search_keeps_candidates_and_reports_unavailable_sources() {
        let drafts =
            ["v4", "v5"].map(|id| Draft::new(Source::Vndb, id.into(), serde_json::Map::new()));
        let result = candidates(
            resolve::Matches {
                drafts: drafts.into(),
                failed_sources: vec![Source::Bgm],
                ..Default::default()
            },
            1,
        );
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
