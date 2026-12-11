use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::vndb::{BATCH_FIELDS, draft};
use crate::metadata::provider::{Context, member, values};
use crate::metadata::transport::{Error, Request, Result};

const BASE: &str = "https://api.vndb.org/kana";
const COLLECTION_FIELDS: &str = "id, labels{id, label}";

#[derive(Clone, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub(crate) enum Action {
    Profile,
    Labels {
        user_id: Option<String>,
    },
    Collection {
        id: String,
        user_id: Option<String>,
    },
    Collections {
        user_id: Option<String>,
    },
    CollectionsPage {
        user_id: String,
        page: u32,
        count: Option<bool>,
    },
    ImportCollections {
        user_id: String,
    },
    UpdateCollection {
        id: String,
        payload: Value,
    },
}

impl Action {
    pub(crate) async fn execute(self, ctx: &Context<'_>) -> Result<Value> {
        match self {
            Self::Profile => profile(ctx).await,
            Self::Labels { user_id } => {
                if !has_token(ctx) {
                    return Ok(json!([]));
                }
                let mut query =
                    Request::get(format!("{BASE}/ulist_labels"))?.params(&[("fields", "count")]);
                if let Some(user_id) = user_id.as_deref().filter(|id| !id.is_empty()) {
                    query = query.params(&[("user", user_id)]);
                }
                fallback(
                    request(ctx, query)
                        .await
                        .map(|response| json!(values(&response["labels"]))),
                    json!([]),
                )
            }
            Self::Collection { id, user_id } => {
                fallback(collection(ctx, &id, user_id.as_deref()).await, Value::Null)
            }
            Self::Collections { user_id } => {
                fallback(collections(ctx, user_id.as_deref()).await, json!([]))
            }
            Self::CollectionsPage {
                user_id,
                page: current,
                count,
            } => {
                let page =
                    collections_page(ctx, &user_id, current, count.unwrap_or_default()).await?;
                Ok(page)
            }
            Self::ImportCollections { user_id } => import_collections(ctx, &user_id).await,
            Self::UpdateCollection { id, payload } => {
                if !has_token(ctx) || id.is_empty() {
                    return Ok(json!(false));
                }
                let request =
                    Request::patch(format!("{BASE}/ulist"), payload)?.path_segment(&id)?;
                fallback(
                    request_with_auth(ctx, request).await.map(|_| json!(true)),
                    json!(false),
                )
            }
        }
    }
}

fn has_token(ctx: &Context<'_>) -> bool {
    ctx.token.is_some_and(|value| !value.is_empty())
}

fn fallback(result: Result<Value>, fallback: Value) -> Result<Value> {
    match result {
        Err(error) if error.code != "metadata_rate_limited" => Ok(fallback),
        result => result,
    }
}

async fn request(ctx: &Context<'_>, request: Request) -> Result<Value> {
    let request = match ctx.token {
        Some(token) => request.header("Authorization", format!("Token {token}")),
        None => request,
    };
    ctx.json(request).await
}

async fn request_with_auth(ctx: &Context<'_>, query: Request) -> Result<Value> {
    if !has_token(ctx) {
        return Err(Error::new("metadata_auth_missing", "VNDB 请求缺少访问凭据"));
    }
    request(ctx, query).await
}

async fn profile(ctx: &Context<'_>) -> Result<Value> {
    if !has_token(ctx) {
        return Ok(Value::Null);
    }
    fallback(
        request(ctx, Request::get(format!("{BASE}/authinfo"))?).await,
        Value::Null,
    )
}

async fn resolve_user_id(ctx: &Context<'_>, user_id: Option<&str>) -> Result<Option<String>> {
    if let Some(user_id) = user_id.filter(|id| !id.is_empty()) {
        return Ok(Some(user_id.to_owned()));
    }
    Ok(profile(ctx).await?["id"].as_str().map(str::to_owned))
}

async fn ulist(ctx: &Context<'_>, body: Value) -> Result<Value> {
    request_with_auth(ctx, Request::post(format!("{BASE}/ulist"), body)?).await
}

async fn collection(ctx: &Context<'_>, id: &str, user_id: Option<&str>) -> Result<Value> {
    if !has_token(ctx) || id.is_empty() {
        return Ok(Value::Null);
    }
    let Some(user_id) = resolve_user_id(ctx, user_id).await? else {
        return Ok(Value::Null);
    };
    let page = ulist(
        ctx,
        json!({
            "user": user_id, "filters": ["id", "=", id], "fields": COLLECTION_FIELDS, "results": 1,
        }),
    )
    .await?;
    Ok(values(&page["results"])
        .first()
        .cloned()
        .unwrap_or_default())
}

async fn collections_page(
    ctx: &Context<'_>,
    user_id: &str,
    page: u32,
    count: bool,
) -> Result<Value> {
    let mut request = json!({
        "user": user_id, "fields": COLLECTION_FIELDS, "results": 100, "page": page,
    });
    if count {
        request["count"] = json!(true);
    }
    let reply = ulist(ctx, request).await?;
    let mut result = Map::from_iter([
        ("results".into(), json!(values(&reply["results"]))),
        ("more".into(), json!(reply["more"] == true)),
    ]);
    member(&mut result, "count", reply.get("count"));
    Ok(Value::Object(result))
}

async fn collections(ctx: &Context<'_>, user_id: Option<&str>) -> Result<Value> {
    if !has_token(ctx) {
        return Ok(json!([]));
    }
    let Some(user_id) = resolve_user_id(ctx, user_id).await? else {
        return Ok(json!([]));
    };
    let mut result = Vec::new();
    for page in 1..=u32::MAX {
        let response = collections_page(ctx, &user_id, page, false).await?;
        let items = values(&response["results"]);
        result.extend_from_slice(items);
        if items.is_empty() || response["more"] != true {
            break;
        }
    }
    Ok(Value::Array(result))
}

async fn import_collections(ctx: &Context<'_>, user_id: &str) -> Result<Value> {
    let fields = format!("id,vote,notes,labels{{id,label}},vn{{{BATCH_FIELDS}}}");
    let mut result = Vec::new();
    for page in 1..=u32::MAX {
        let response = ulist(
            ctx,
            json!({
                "user": user_id, "fields": fields, "results": 100, "page": page,
            }),
        )
        .await?;
        let items = values(&response["results"]);
        for item in items {
            let Some(novel) = item["vn"].as_object() else {
                continue;
            };
            let mut novel = novel.clone();
            if novel.get("id").is_none_or(Value::is_null) {
                // VNDB 可省略嵌套 ID，收藏记录与嵌套元数据指向同一条作品。
                novel.insert("id".into(), item["id"].clone());
            }
            let meta = draft(&Value::Object(novel), ctx.spoiler_level)?;
            let mut collection = Map::from_iter([
                ("id".into(), item["id"].clone()),
                ("labels".into(), json!(values(&item["labels"]))),
                ("metadata".into(), json!(meta)),
            ]);
            member(&mut collection, "vote", item.get("vote"));
            member(&mut collection, "notes", item.get("notes"));
            result.push(Value::Object(collection));
        }
        if items.is_empty() || response["more"] != true {
            break;
        }
    }
    Ok(Value::Array(result))
}
