use super::provider::{Draft, Record, Source};
use super::service::{Operation, Preferences, Reply, with_session};
use super::transport::{Error, Result};
use sea_orm::DatabaseConnection;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ResolveRequest {
    Get {
        source: Source,
        id: String,
        sources: Vec<Source>,
        expand: bool,
    },
    Search {
        steam_app_id: Option<u32>,
        query: String,
        limit: u32,
        sources: Vec<Source>,
    },
    Ids {
        ids: HashMap<Source, String>,
    },
    Select {
        drafts: Vec<Draft>,
        mixed: bool,
        #[serde(default)]
        expand: bool,
        finalize: Option<bool>,
        sources: Vec<Source>,
    },
    Expand {
        drafts: [Draft; 1],
        sources: Vec<Source>,
        #[serde(default)]
        expand: bool,
    },
}

pub(super) fn with_tag_origins(draft: Draft) -> Result<Value> {
    let mut metadata =
        serde_json::to_value(&draft).map_err(|error| Error::parse(error.to_string()))?;
    if !draft.tag_origins.is_empty() {
        metadata["tag_origins"] = json!(draft.tag_origins);
    }
    Ok(metadata)
}

#[derive(Default, Debug)]
pub(super) struct Matches {
    pub ids: HashMap<Source, Vec<String>>,
    pub drafts: Vec<Draft>,
    pub failed_sources: Vec<Source>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Policy {
    // 确认候选必须拿到所选来源全部详情，避免刷新时误删旧资料。
    Required,
    Mixed,
    Cli,
    Optional,
}

fn failure(source: Source, mut error: Error, policy: Policy) -> Result<Error> {
    error.source = Some(source);
    if policy == Policy::Required
        || error.code == "metadata_lookup_cancelled"
        || (policy == Policy::Mixed
            && (error.rate_limit.is_some()
                || (source == Source::Bgm
                    && (error.status == Some(401) || error.code == "oauth_auth_expired"))))
    {
        return Err(error);
    }
    Ok(error)
}

async fn request(
    db: &DatabaseConnection,
    preferences: &Preferences,
    operations: Vec<(Source, Operation)>,
    policy: Policy,
) -> Result<Matches> {
    let mut tasks = tokio::task::JoinSet::new();
    for (source, operation) in operations {
        let db = db.clone();
        let preferences = preferences.clone();
        tasks.spawn(async move {
            (
                source,
                with_session(&db, source, operation, &preferences).await,
            )
        });
    }
    let mut replies = HashMap::new();
    while let Some(task) = tasks.join_next().await {
        let (source, reply) =
            task.map_err(|_| Error::new("mixed_sources_failed", "混合元数据查询失败"))?;
        let reply = match reply {
            Err(error) => Err(failure(source, error, policy)?),
            ok => ok,
        };
        replies.insert(source, reply);
    }
    collect(replies, policy)
}

fn collect(mut replies: HashMap<Source, Result<Reply>>, policy: Policy) -> Result<Matches> {
    if policy != Policy::Optional && !replies.is_empty() && replies.values().all(Result::is_err) {
        if replies.values().all(|result| {
            result
                .as_ref()
                .is_err_and(|error| error.code == "metadata_not_found" || error.status == Some(404))
        }) {
            return Err(Error::not_found());
        }
        return Err(Error::new(
            "mixed_sources_failed",
            "已尝试的混合来源均未返回结果",
        ));
    }
    let mut matches = Matches::default();
    for source in Source::ALL {
        match replies.remove(&source) {
            Some(Ok(Reply::Ids(ids))) => {
                matches.ids.insert(source, ids);
            }
            Some(Ok(Reply::Candidates(drafts))) => matches.drafts.extend(drafts),
            Some(Ok(Reply::Detail(draft))) => matches.drafts.push(draft),
            Some(Err(_)) => matches.failed_sources.push(source),
            _ => {}
        }
    }
    Ok(matches)
}

pub(crate) async fn lookup(
    db: &DatabaseConnection,
    preferences: &Preferences,
    source: Source,
    external_id: &str,
) -> Result<Value> {
    let id = external_id.trim().to_ascii_lowercase();
    let number = match source {
        Source::Bgm => id.as_str(),
        Source::Vndb => id.strip_prefix('v').ok_or_else(Error::invalid_id)?,
        _ => return Err(Error::invalid_id()),
    };
    if number.starts_with('0')
        || !number.bytes().all(|c| c.is_ascii_digit())
        || number.parse::<u64>().is_err()
    {
        return Err(Error::invalid_id());
    }
    let operations = [Source::Hikarinagi, Source::Kun]
        .into_iter()
        .map(|target| {
            (
                target,
                Operation::Lookup {
                    source,
                    external_id: id.clone(),
                },
            )
        })
        .collect();
    let result = request(db, preferences, operations, Policy::Cli).await?;
    Ok(
        json!({"source":source,"external_id":id,"matches":result.ids,"failed_sources":result.failed_sources}),
    )
}

pub(super) async fn search(
    db: &DatabaseConnection,
    preferences: &Preferences,
    query: &str,
    limit: u32,
    sources: &[Source],
    steam_app_id: Option<u32>,
    policy: Policy,
) -> Result<Matches> {
    if steam_app_id == Some(0) {
        return Err(Error::invalid_id());
    }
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
    let operations = Source::ALL
        .into_iter()
        .filter(|s| sources.contains(s))
        .map(|source| {
            (
                source,
                Operation::Search {
                    query: query.to_owned(),
                    steam_app_id,
                    limit,
                },
            )
        })
        .collect();
    let policy = if sources.len() == 1 {
        Policy::Required
    } else {
        policy
    };
    request(db, preferences, operations, policy).await
}

async fn details(
    db: &DatabaseConnection,
    preferences: &Preferences,
    ids: &HashMap<Source, String>,
    policy: Policy,
) -> Result<Matches> {
    let operations = ids
        .iter()
        .map(|(&source, id)| {
            let id = id.trim();
            if id.is_empty() || id.len() > 256 || id.contains('\0') {
                return Err(Error::invalid_id());
            }
            Ok((
                source,
                Operation::Get {
                    external_id: id.into(),
                },
            ))
        })
        .collect::<Result<_>>()?;
    request(db, preferences, operations, policy).await
}

pub(super) async fn detail(
    db: &DatabaseConnection,
    preferences: &Preferences,
    source: Source,
    id: String,
) -> Result<Draft> {
    let mut matches = details(
        db,
        preferences,
        &HashMap::from([(source, id)]),
        Policy::Required,
    )
    .await?;
    matches.drafts.pop().ok_or_else(Error::not_found)
}

pub(super) async fn by_ids(
    db: &DatabaseConnection,
    preferences: &Preferences,
    ids: HashMap<Source, String>,
    cli: bool,
) -> Result<Value> {
    if ids.is_empty() {
        return Err(Error::invalid_id());
    }
    let policy = if cli { Policy::Cli } else { Policy::Mixed };
    let matches = details(db, preferences, &ids, policy).await?;
    // 关联身份不能补回已清空项，也不能替换请求失败的另一个作品。
    finish(
        matches,
        |record| {
            ids.get(&record.source)
                .is_some_and(|id| !record.data.is_null() || id.trim() == record.external_id)
        },
        cli,
    )
}

fn finish(matches: Matches, keep: impl Fn(&Record) -> bool, cli: bool) -> Result<Value> {
    let mut origins = vec![];
    let mut refs = vec![];
    let mut records = reina_metadata::merge_sources(
        matches.drafts.into_iter().flat_map(|draft| {
            if !draft.tag_origins.is_empty() && draft.id_type == Source::Kun {
                origins = draft.tag_origins;
                refs = draft
                    .sources
                    .iter()
                    .filter(|r| r.data.is_null())
                    .cloned()
                    .collect();
            }
            draft.sources
        }),
        &Source::ALL,
    );
    records.retain(keep);
    let mut full = records.iter().filter(|r| !r.data.is_null());
    let first = full.next().ok_or_else(Error::not_found)?;
    let id_type = if full.next().is_some() {
        json!("mixed")
    } else {
        json!(first.source)
    };
    reina_metadata::tags::clean(&mut records, &Source::Kun, &origins, &refs);
    let mut result = json!({"data":{"id_type":id_type,"sources":records},"failed_sources":matches.failed_sources});
    if !origins.is_empty() {
        // 离线重新选源和更新时保留旧来源都需要原始归属。
        let target = if cli {
            &mut result
        } else {
            &mut result["data"]
        };
        target["tag_origins"] = json!(origins);
        target["tag_refs"] = json!(refs);
    }
    Ok(result)
}

pub(super) async fn complete(
    db: &DatabaseConnection,
    preferences: &Preferences,
    draft: Draft,
    sources: &[Source],
    expand: bool,
    cli: bool,
) -> Result<Value> {
    let origin = draft.id_type;
    let mut matches = Matches::default();
    if expand {
        // 只从原始草稿提取一跳目标，保留已有完整资料，增强失败不影响主源。
        let ids = Source::ALL
            .into_iter()
            .filter(|s| *s != origin && sources.contains(s))
            .filter_map(|source| {
                let r = draft.sources.iter().find(|r| r.source == source)?;
                (r.data.is_null() && !r.external_id.trim().is_empty() && r.external_id.len() <= 256)
                    .then(|| (source, r.external_id.clone()))
            })
            .take(4)
            .collect();
        matches = details(db, preferences, &ids, Policy::Optional).await?;
    }
    matches.drafts.insert(0, draft);
    finish(
        matches,
        |r| r.source == origin || sources.contains(&r.source),
        cli,
    )
}

async fn select(
    db: &DatabaseConnection,
    preferences: &Preferences,
    drafts: Vec<Draft>,
) -> Result<Matches> {
    let mut ids = HashMap::new();
    let mut candidates = HashMap::new();
    let mut ready = Vec::new();
    for draft in drafts {
        let source = draft.id_type;
        let primary = draft
            .sources
            .iter()
            .find(|r| r.source == source && r.data.is_object())
            .ok_or_else(Error::invalid_id)?;
        if primary.external_id.trim().is_empty()
            || candidates.contains_key(&source)
            || ready.iter().any(|d: &Draft| d.id_type == source)
        {
            return Err(Error::invalid_id());
        }
        if draft.steam_match.is_some() || matches!(source, Source::Bgm | Source::Vndb) {
            ready.push(draft);
        } else {
            ids.insert(source, primary.external_id.clone());
            candidates.insert(source, draft);
        }
    }
    let mut matches = details(db, preferences, &ids, Policy::Required).await?;
    for draft in &mut matches.drafts {
        if let Some(candidate) = candidates.remove(&draft.id_type)
            && let Some(base) = candidate
                .sources
                .into_iter()
                .find(|r| r.source == draft.id_type)
            && let Some(detail) = draft.sources.iter_mut().find(|r| r.source == draft.id_type)
        {
            reina_metadata::merge_detail(base.data, detail, &Source::Kun);
        }
    }
    matches.drafts.extend(ready);
    Ok(matches)
}

pub(super) async fn resolve(
    db: &DatabaseConnection,
    preferences: &Preferences,
    request: ResolveRequest,
) -> Result<Value> {
    match request {
        ResolveRequest::Get {
            source,
            id,
            sources,
            expand,
        } => {
            let draft = detail(db, preferences, source, id).await?;
            complete(db, preferences, draft, &sources, expand, false).await
        }
        ResolveRequest::Search {
            steam_app_id,
            query,
            limit,
            sources,
        } => {
            let matches = search(
                db,
                preferences,
                &query,
                limit,
                &sources,
                steam_app_id,
                Policy::Mixed,
            )
            .await?;
            let drafts = matches
                .drafts
                .into_iter()
                .map(with_tag_origins)
                .collect::<Result<Vec<_>>>()?;
            Ok(json!({"drafts":drafts,"failed_sources":matches.failed_sources}))
        }
        ResolveRequest::Ids { ids } => by_ids(db, preferences, ids, false).await,
        ResolveRequest::Expand {
            drafts: [draft],
            sources,
            expand,
        } => complete(db, preferences, draft, &sources, expand, false).await,
        ResolveRequest::Select {
            drafts,
            mixed,
            expand,
            finalize,
            sources,
        } => {
            if drafts.is_empty() || (!mixed && drafts.len() != 1) {
                return Err(Error::invalid_id());
            }
            let mut matches = select(db, preferences, drafts).await?;
            if mixed {
                return finish(matches, |r| !r.data.is_null(), false);
            }
            let mut draft = matches.drafts.pop().ok_or_else(Error::not_found)?;
            if finalize == Some(false) {
                draft
                    .sources
                    .retain(|r| r.source == draft.id_type || sources.contains(&r.source));
                return Ok(json!({"data":with_tag_origins(draft)?,"failed_sources":[]}));
            }
            complete(db, preferences, draft, &sources, expand, false).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repository::games_repository::tests::setup_database;

    #[tokio::test]
    async fn selecting_complete_hits_does_not_request_details_or_restore_unselected_links() {
        let request = serde_json::from_value(json!({
            "action":"select","mixed":true,"sources":["bgm","vndb","kun"],
            "drafts":[
                {"id_type":"vndb","sources":[{"source":"vndb","external_id":"v4","data":{"tags":["原文"]}}]},
                {"id_type":"bgm","sources":[{"source":"bgm","external_id":"13","data":{"name":"作品"}},
                    {"source":"kun","external_id":"86","data":null}]}
            ]
        })).unwrap();
        let result = resolve(&setup_database().await, &Preferences::default(), request)
            .await
            .unwrap();
        assert_eq!(result["data"]["id_type"], "mixed");
        assert_eq!(
            result["data"]["sources"],
            json!([
                {"source":"bgm","external_id":"13","data":{"name":"作品"}},
                {"source":"vndb","external_id":"v4","data":{"tags":["原文"]}}
            ])
        );
    }

    #[tokio::test]
    async fn mixed_steam_selection_keeps_both_choices_without_expanding_links() {
        let request = serde_json::from_value(json!({
            "action":"select","mixed":true,"sources":["kun","hikarinagi"],
            "drafts":[
                {"id_type":"kun","steam_match":"candidate","sources":[
                    {"source":"kun","external_id":"12","data":{"name":"A"}},
                    {"source":"bgm","external_id":"15","data":null}]},
                {"id_type":"hikarinagi","steam_match":"candidate","sources":[
                    {"source":"hikarinagi","external_id":"45","data":{"name":"B"}},
                    {"source":"bgm","external_id":"16","data":null}]}
            ]
        }))
        .unwrap();
        let result = resolve(&setup_database().await, &Preferences::default(), request)
            .await
            .unwrap();
        assert_eq!(
            result["data"]["sources"],
            json!([
                {"source":"hikarinagi","external_id":"45","data":{"name":"B"}},
                {"source":"kun","external_id":"12","data":{"name":"A"}}
            ])
        );
    }

    #[tokio::test]
    async fn expansion_keeps_existing_details_without_querying_disabled_links() {
        let request = serde_json::from_value(json!({
            "action":"expand","expand":true,"sources":["vndb"],
            "drafts":[{"id_type":"kun","sources":[
                {"source":"kun","external_id":"86","data":{"name":"作品"}},
                {"source":"vndb","external_id":"v4","data":{"summary":"已有"}},
                {"source":"bgm","external_id":"13","data":null}
            ]}]
        }))
        .unwrap();
        let result = resolve(&setup_database().await, &Preferences::default(), request)
            .await
            .unwrap();
        assert_eq!(result["data"]["sources"].as_array().unwrap().len(), 2);
        assert_eq!(result["data"]["sources"][0]["data"]["summary"], "已有");
        assert_eq!(result["failed_sources"], json!([]));
    }

    #[test]
    fn lookup_distinguishes_a_miss_from_a_failed_provider() {
        let replies = HashMap::from([
            (Source::Hikarinagi, Err(Error::invalid_id())),
            (Source::Kun, Ok(Reply::Ids(vec![]))),
        ]);
        let hits = collect(replies, Policy::Cli).unwrap();
        assert!(hits.ids[&Source::Kun].is_empty());
        assert!(!hits.ids.contains_key(&Source::Hikarinagi));
        assert_eq!(hits.failed_sources, [Source::Hikarinagi]);
    }

    #[test]
    fn ordinary_failures_are_partial_but_auth_and_cancellation_propagate() {
        let results = HashMap::from([
            (Source::Bgm, Err(Error::not_found())),
            (Source::Vndb, Ok(Reply::Candidates(vec![]))),
        ]);
        assert_eq!(
            collect(results, Policy::Mixed).unwrap().failed_sources,
            [Source::Bgm]
        );
        let all_missing = || HashMap::from([(Source::Bgm, Err(Error::not_found()))]);
        assert_eq!(
            collect(all_missing(), Policy::Mixed).unwrap_err().code,
            "metadata_not_found"
        );
        assert_eq!(
            collect(all_missing(), Policy::Optional)
                .unwrap()
                .failed_sources,
            [Source::Bgm]
        );
        let mut unauthorized = Error::new("request_failed", "授权失败");
        unauthorized.status = Some(401);
        assert_eq!(
            failure(Source::Bgm, unauthorized, Policy::Mixed)
                .unwrap_err()
                .source,
            Some(Source::Bgm)
        );
        let cancelled = Error::new("metadata_lookup_cancelled", "取消");
        assert!(failure(Source::Kun, cancelled, Policy::Optional).is_err());
    }
}
