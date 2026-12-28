use serde::Deserialize;
use serde_json::{Value, json};

use crate::metadata::provider::{Context, numeric_id, values};
use crate::metadata::transport::{Request, Result};

const BASE: &str = "https://api.bgm.tv/v0";

#[derive(Clone, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub(crate) enum Action {
    Profile,
    TokenStatus,
    Collection {
        username: String,
        id: String,
    },
    CollectionsPage {
        username: String,
        limit: u32,
        offset: u64,
    },
    Collections {
        username: String,
    },
    UpdateCollection {
        id: String,
        payload: Value,
    },
}

impl Action {
    pub(crate) async fn execute(self, ctx: &Context<'_>) -> Result<Value> {
        match self {
            Self::Profile => {
                ctx.json(Request::get(format!("{BASE}/me"))?.bearer(ctx.token))
                    .await
            }
            Self::TokenStatus => {
                ctx.json(
                    Request::post("https://bgm.tv/oauth/token_status", Value::Null)?
                        .unmetered()
                        .bearer(ctx.token),
                )
                .await
            }
            Self::Collection { username, id } => {
                let request = Request::get(format!("{BASE}/users"))?
                    .path_segment(&username)?
                    .path_segment("collections")?
                    .path_segment(numeric_id(&id)?)?;
                match collection_json(ctx, request).await {
                    Err(error) if error.status == Some(404) => Ok(Value::Null),
                    result => result,
                }
            }
            Self::CollectionsPage {
                username,
                limit,
                offset,
            } => page(ctx, &username, limit, offset).await,
            Self::Collections { username } => {
                let mut result = Vec::new();
                let mut offset = 0;
                loop {
                    let page = page(ctx, &username, 50, offset).await?;
                    let data = values(&page["data"]);
                    result.extend_from_slice(data);
                    let next = page["offset"]
                        .as_u64()
                        .unwrap_or(offset)
                        .saturating_add(page["limit"].as_u64().unwrap_or(50));
                    if data.is_empty()
                        || next <= offset
                        || next >= page["total"].as_u64().unwrap_or_default()
                    {
                        break;
                    }
                    offset = next;
                }
                Ok(Value::Array(result))
            }
            Self::UpdateCollection { id, payload } => {
                let request = Request::post(
                    format!("{BASE}/users/-/collections/{}", numeric_id(&id)?),
                    payload,
                )?
                .mutation();
                collection_json(ctx, request).await?;
                Ok(json!(true))
            }
        }
    }
}

async fn collection_json(ctx: &Context<'_>, request: Request) -> Result<Value> {
    let read = request.method.as_str() == "GET";
    ctx.json(request.bearer(ctx.token))
        .await
        .map_err(|mut error| {
            if error.status == Some(403)
                && error
                    .body
                    .as_deref()
                    .is_some_and(|body| body["description"] == "insufficient token scope")
            {
                (error.code, error.message) = if read {
                    (
                        "bgm_collection_read_scope_required",
                        "Bangumi 授权缺少收藏读取权限".into(),
                    )
                } else {
                    (
                        "bgm_collection_write_scope_required",
                        "Bangumi 授权缺少收藏修改权限".into(),
                    )
                };
            }
            error
        })
}

async fn page(ctx: &Context<'_>, username: &str, limit: u32, offset: u64) -> Result<Value> {
    let request = Request::get(format!("{BASE}/users"))?
        .path_segment(username)?
        .path_segment("collections")?
        .params(&[
            ("subject_type", "4"),
            ("limit", &limit.to_string()),
            ("offset", &offset.to_string()),
        ]);
    let page = collection_json(ctx, request).await?;
    Ok(json!({
        "total": page["total"].as_u64().unwrap_or_default(),
        "limit": page["limit"].as_u64().unwrap_or(u64::from(limit)),
        "offset": page["offset"].as_u64().unwrap_or(offset),
        "data": values(&page["data"]),
    }))
}
