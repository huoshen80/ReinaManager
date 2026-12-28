use serde_json::Value;

use std::collections::{BTreeSet, VecDeque};
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::json;

use super::provider::{Context, Source, registry};
use super::transport::{Error, Request, Result, Transport};

const BASELINE: &str = include_str!("tests/provider_contract.json");

#[test]
fn baseline_records_search_and_details_for_every_current_source() {
    let baseline: Value = serde_json::from_str(BASELINE).unwrap();
    let cases = baseline["cases"].as_array().unwrap();
    let actual: BTreeSet<_> = cases
        .iter()
        .map(|case| {
            assert_eq!(
                case["requests"].as_array().unwrap().len(),
                case["responses"].as_array().unwrap().len()
            );
            (
                case["source"].as_str().unwrap(),
                case["operation"].as_str().unwrap(),
            )
        })
        .collect();
    let expected: BTreeSet<_> = [
        "bgm",
        "vndb",
        "hikarinagi",
        "ymgal",
        "kun",
        "dlsite",
        "erogamescape",
    ]
    .into_iter()
    .flat_map(|source| [(source, "search"), (source, "get")])
    .collect();
    assert_eq!(actual, expected);
    assert_eq!(cases.len(), expected.len());
}

struct Replay {
    steps: Mutex<VecDeque<(Value, Value)>>,
}

#[async_trait]
impl Transport for Replay {
    async fn send(&self, mut request: Request) -> Result<String> {
        let (expected, reply) = self
            .steps
            .lock()
            .unwrap()
            .pop_front()
            .expect("出现基线外的请求");
        let mut query = request
            .url
            .query_pairs()
            .into_owned()
            .filter(|(key, _)| key != "client_secret")
            .collect::<Vec<_>>();
        query.sort_unstable();
        if request.url.query().is_some() {
            request.url.set_query(None);
            request.url.query_pairs_mut().extend_pairs(query);
        }
        let actual = json!({
            "url": request.url,
            "method": request.method.as_str(),
            "body": request.body,
            "authenticated": request.headers.iter().any(|(key, _)| key.eq_ignore_ascii_case("authorization")),
        });
        assert_eq!(actual, expected);
        if let Some(status) = reply["$status"].as_u64() {
            let mut error = Error::new("http_response_error", "基线 HTTP 错误");
            error.status = Some(status as u16);
            error.body = reply.get("body").cloned().map(Box::new);
            return Err(error);
        }
        Ok(match reply {
            Value::String(html) => html,
            json => json.to_string(),
        })
    }
}

#[tokio::test]
async fn native_providers_replay_recorded_typescript_contract() {
    let baseline: Value = serde_json::from_str(BASELINE).unwrap();
    for case in baseline["cases"].as_array().unwrap() {
        let source: Source = serde_json::from_value(case["source"].clone()).unwrap();
        let operation = case["operation"].as_str().unwrap();
        let input = case["input"].as_str().unwrap();
        let requests = case["requests"].as_array().unwrap();
        let responses = case["responses"].as_array().unwrap();
        let replay = Replay {
            steps: Mutex::new(
                requests
                    .iter()
                    .cloned()
                    .zip(responses.iter().cloned())
                    .collect(),
            ),
        };
        let context = Context {
            transport: &replay,
            token: Some("fixture-token"),
            language: baseline["language"].as_str().unwrap(),
            spoiler_level: baseline["spoiler_level"].as_u64().unwrap() as u8,
            references_only: false,
        };
        let provider = registry(source);
        let actual = match operation {
            "search" => json!(
                provider
                    .search(&context, input, baseline["limit"].as_u64().unwrap() as u32)
                    .await
                    .unwrap_or_else(|error| panic!("{source:?} {operation} {error:?}"))
            ),
            "get" => json!(
                provider
                    .get(&context, input)
                    .await
                    .unwrap_or_else(|error| panic!("{source:?} {operation} {error:?}"))
            ),
            _ => unreachable!(),
        };
        assert_json(
            &actual,
            &case["expected"],
            &format!("{source:?} {operation}"),
        );
        assert!(
            replay.steps.lock().unwrap().is_empty(),
            "{source:?} {operation} 漏发请求"
        );
    }
}

fn assert_json(actual: &Value, expected: &Value, path: &str) {
    match (actual, expected) {
        (Value::Number(actual), Value::Number(expected)) => {
            assert_eq!(actual.as_f64(), expected.as_f64(), "{path}");
        }
        (Value::Array(actual), Value::Array(expected)) => {
            assert_eq!(actual.len(), expected.len(), "{path}");
            for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                assert_json(actual, expected, &format!("{path}[{index}]"));
            }
        }
        (Value::Object(actual), Value::Object(expected)) => {
            assert_eq!(
                actual.keys().collect::<Vec<_>>(),
                expected.keys().collect::<Vec<_>>(),
                "{path}"
            );
            for (key, expected) in expected {
                assert_json(&actual[key], expected, &format!("{path}.{key}"));
            }
        }
        _ => assert_eq!(actual, expected, "{path}"),
    }
}

fn requested(method: &str, url: &str, body: Value, authenticated: bool) -> Value {
    json!({ "method": method, "url": url, "body": body, "authenticated": authenticated })
}

fn test_context(replay: &Replay) -> Context<'_> {
    Context {
        transport: replay,
        token: Some("fixture-token"),
        language: "zh-CN",
        spoiler_level: 0,
        references_only: false,
    }
}

#[tokio::test]
async fn hikarinagi_v4_follows_merges_and_drops_conflicting_links() {
    let detail = |id| {
        requested(
            "GET",
            &format!("https://api.hikarinagi.org/v4/galgames/{id}"),
            Value::Null,
            true,
        )
    };
    let merged = |id| json!({"$status":404,"body":{"error":{"code":"WIKI_RESOURCE_MERGED","details":{"merged_into":id}}}});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (detail(8), merged(9)),
            (
                detail(9),
                json!({"data":{"id":9, "title":{"original":"Game"}, "release":{"date":"2020"},
            "rating":{"average":null},"external_ids":[{"site":"VNDB","value":"v1"},{"site":"VNDB","value":"v2"}]}}),
            ),
            (detail(8), merged(8)),
        ])),
    };
    let ctx = test_context(&replay);
    let provider = registry(Source::Hikarinagi);
    let draft = provider.get(&ctx, "8").await.unwrap();
    assert_eq!(draft.sources.len(), 1);
    assert_eq!(draft.sources[0].external_id, "9");
    assert_eq!(draft.sources[0].data["date"], "2020");
    assert!(draft.sources[0].data.get("score").is_none());
    assert_eq!(provider.get(&ctx, "8").await.unwrap_err().status, Some(404));
}

#[tokio::test]
async fn hikarinagi_v4_records_keep_missing_fields_and_permission_errors_distinct() {
    use super::providers::hikarinagi_account::Action;
    let get = |suffix: &str| {
        requested(
            "GET",
            &format!("https://api.hikarinagi.org/v4/me{suffix}"),
            Value::Null,
            true,
        )
    };
    let patch = |body| {
        requested(
            "PATCH",
            "https://api.hikarinagi.org/v4/me/records/galgames/8",
            body,
            true,
        )
    };
    let status = json!({"status":"GOING"});
    let review = json!({"score":null,"review":{"text":"好","spoiler":false}});
    let page = json!({"items":[{"work":{"id":8},"record":{"status":"PLAN"}}],"meta":{"page":1,"page_size":100,"total_pages":1,"total_items":1}});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (get(""), json!({"data":{"id":1,"avatar":{"url":"test"}}})),
            (
                get("/records?page=1&page_size=100&type=GALGAME"),
                json!({"data":page}),
            ),
            (get("/records/galgames/8"), json!({"data":null})),
            (get("/records/galgames/8"), json!({"$status":404})),
            (patch(status.clone()), json!({"data":status})),
            (patch(review.clone()), json!({"data":review})),
            (
                patch(status.clone()),
                json!({"$status":403,"body":{"error":{"code":"AUTH_FORBIDDEN"}}}),
            ),
            (
                patch(status.clone()),
                json!({"$status":403,"body":{"error":{"code":"USER_BANNED"}}}),
            ),
            (
                patch(status.clone()),
                json!({"$status":422,"body":{"error":{"code":"COMMON_VALIDATION_FAILED"}}}),
            ),
        ])),
    };
    let ctx = test_context(&replay);
    assert_eq!(
        Action::Profile.execute(&ctx).await.unwrap()["avatar"]["url"],
        "test"
    );
    assert_eq!(
        Action::RatesPage {
            page: 1,
            page_size: 100
        }
        .execute(&ctx)
        .await
        .unwrap(),
        page
    );
    let single = Action::WorkRate { id: "8".into() };
    assert_eq!(single.clone().execute(&ctx).await.unwrap(), Value::Null);
    assert_eq!(single.execute(&ctx).await.unwrap_err().status, Some(404));
    let save = |payload| Action::UpdateWorkRate {
        id: "8".into(),
        payload,
    };
    for payload in [status.clone(), review] {
        assert_eq!(save(payload).execute(&ctx).await.unwrap(), true);
    }
    for code in [
        "hikarinagi_scope_required",
        "hikarinagi_user_banned",
        "hikarinagi_validation_failed",
    ] {
        assert_eq!(
            save(status.clone()).execute(&ctx).await.unwrap_err().code,
            code
        );
    }
}

#[tokio::test]
async fn bgm_collections_distinguish_missing_scopes_from_other_failures() {
    use super::providers::bgm_account::Action;

    let payload = json!({"type": 3});
    for (status, description, expected) in [
        (
            403,
            "insufficient token scope",
            "bgm_collection_write_scope_required",
        ),
        (403, "forbidden", "http_response_error"),
        (401, "insufficient token scope", "http_response_error"),
    ] {
        let replay = Replay {
            steps: Mutex::new(VecDeque::from([(
                requested(
                    "POST",
                    "https://api.bgm.tv/v0/users/-/collections/8",
                    payload.clone(),
                    true,
                ),
                json!({"$status": status, "body": {"description": description}}),
            )])),
        };
        let error = Action::UpdateCollection {
            id: "8".into(),
            payload: payload.clone(),
        }
        .execute(&test_context(&replay))
        .await
        .unwrap_err();
        assert_eq!(error.code, expected);
        assert_eq!(error.status, Some(status));
    }

    let denied = json!({"$status": 403, "body": {"description": "insufficient token scope"}});
    let item = requested(
        "GET",
        "https://api.bgm.tv/v0/users/test/collections/8",
        Value::Null,
        true,
    );
    let list = requested(
        "GET",
        "https://api.bgm.tv/v0/users/test/collections?limit=50&offset=0&subject_type=4",
        Value::Null,
        true,
    );
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (item.clone(), denied.clone()),
            (list, denied),
            (item, json!({"$status": 404})),
        ])),
    };
    let ctx = test_context(&replay);
    let single = Action::Collection {
        username: "test".into(),
        id: "8".into(),
    };
    for action in [
        single.clone(),
        Action::Collections {
            username: "test".into(),
        },
    ] {
        let error = action.execute(&ctx).await.unwrap_err();
        assert_eq!(error.code, "bgm_collection_read_scope_required");
        assert_eq!(error.status, Some(403));
    }
    assert_eq!(single.execute(&ctx).await.unwrap(), Value::Null);
}

#[tokio::test]
async fn nextmoe_aliases_stop_on_loops_and_ignore_ambiguous_references() {
    let request = |id| {
        requested(
            "GET",
            &format!(
                "https://api.nextmoe.dev/v2/catalog/works/{id}?fields=medium%2Crefs&include=refs&nsfw=true&spoiler=none"
            ),
            Value::Null,
            true,
        )
    };
    let merged = |id| json!({"$status": 404, "body": {"code": "ENTITY_MERGED", "object": "work", "current_id": id}});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (request("1"), merged("2")),
            (
                request("2"),
                json!({"object": "work", "medium": "galgame", "id": "2", "refs": [
                    {"source": "bangumi", "external_id": "11"},
                    {"source": "bangumi", "external_id": "12"},
                    {"source": "vndb", "external_id": " V4 "},
                    {"source": "vndb", "external_id": "r34"}
                ]}),
            ),
            (request("1"), merged("2")),
            (request("2"), merged("1")),
        ])),
    };
    let context = Context {
        references_only: true,
        ..test_context(&replay)
    };
    let source = registry(Source::Kun);
    let result = source.get(&context, "1").await.unwrap();
    assert_eq!(
        json!(result),
        json!({"id_type": "kun", "sources": [
            {"source": "kun", "external_id": "2", "data": null},
            {"source": "vndb", "external_id": "v4", "data": null}
        ]})
    );
    let error = source.get(&context, "1").await.unwrap_err();
    assert_eq!(error.status, Some(404));
    assert!(replay.steps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nextmoe_account_updates_preserve_existing_fields_on_replace() {
    use super::providers::nextmoe_account::Action;
    let state = "https://api.nextmoe.dev/v2/me/work-states/40";
    let rating = "https://api.nextmoe.dev/v2/me/ratings/40";
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (
                requested("GET", state, Value::Null, true),
                json!({"completion": "all"}),
            ),
            (
                requested(
                    "PUT",
                    state,
                    json!({"state": "done", "completion": "all"}),
                    true,
                ),
                Value::Null,
            ),
            (
                requested("PUT", state, json!({"state": "wish"}), true),
                Value::Null,
            ),
            (
                requested("GET", rating, Value::Null, true),
                json!({"recommend": "yes", "aspect_scores": {"music": 8}}),
            ),
            (
                requested(
                    "PUT",
                    rating,
                    json!({
                        "overall": 7, "short_summary": "样本", "spoiler_level": "portion",
                        "recommend": "yes", "aspect_scores": {"music": 8},
                    }),
                    true,
                ),
                Value::Null,
            ),
        ])),
    };
    let context = test_context(&replay);
    for state in ["done", "wish"] {
        let action = Action::UpdateWorkState {
            id: "40".into(),
            state: state.into(),
        };
        assert_eq!(action.execute(&context).await.unwrap(), true);
    }
    let action = Action::UpdateRating {
        id: "40".into(),
        overall: 7.0,
        short_summary: "样本".into(),
        spoiler_level: "portion".into(),
    };
    assert_eq!(action.execute(&context).await.unwrap(), true);
    assert!(replay.steps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn vndb_collection_import_accepts_legacy_nested_records_without_id() {
    use super::providers::vndb_account::Action;
    let request = requested(
        "POST",
        "https://api.vndb.org/kana/ulist",
        json!({
            "user": "u1", "fields": "id,vote,notes,labels{id,label},vn{id,titles{title,lang,main},aliases,image{url},released,rating,tags{name,rating,spoiler},description,developers{name},length_minutes}",
            "results": 100, "page": 1,
        }),
        true,
    );
    let response = json!({"more": false, "results": [
        {"id": "v1", "notes": "备注", "vote": 75, "vn": {
            "titles": [{"title": "Fixture", "main": true, "lang": "ja"}],
            "tags": [{"name": "No Sexual Content", "spoiler": 0, "rating": 1}],
        }},
        {"id": "v2"}
    ]});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([(request, response)])),
    };
    let result = Action::ImportCollections {
        user_id: "u1".into(),
    }
    .execute(&test_context(&replay))
    .await
    .unwrap();
    assert_eq!(
        result,
        json!([{
            "id": "v1", "notes": "备注", "vote": 75, "labels": [],
            "metadata": {"id_type": "vndb", "sources": [{
                "source": "vndb", "external_id": "v1", "data": {
                    "name": "Fixture", "name_cn": "", "all_titles": ["Fixture"],
                    "aliases": [], "tags": ["No Sexual Content"],
                    "score": null, "average_hours": null, "nsfw": false
                }
            }]}
        }])
    );
    assert!(replay.steps.lock().unwrap().is_empty());
}
