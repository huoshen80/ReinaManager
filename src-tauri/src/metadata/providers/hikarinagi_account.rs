use serde::Deserialize;
use serde_json::{Value, json};

use crate::metadata::provider::{Context, numeric_id, values};
use crate::metadata::transport::{Request, Result};

const BASE: &str = "https://api.hikarinagi.org/v3/user/me";

#[derive(Clone, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub(crate) enum Action {
    Profile,
    WorkRate { id: String },
    RatesPage { page: u32, page_size: u32 },
    UpdateWorkRate { id: String, payload: Value },
}

impl Action {
    pub(crate) async fn execute(self, ctx: &Context<'_>) -> Result<Value> {
        match self {
            Self::Profile => request(ctx, Request::get(BASE)?).await,
            Self::WorkRate { id } => {
                let url = format!("{BASE}/rates/galgames/{}", numeric_id(&id)?);
                match request(ctx, Request::get(url)?).await {
                    Err(error) if error.status == Some(404) => Ok(Value::Null),
                    result => result,
                }
            }
            Self::RatesPage { page, page_size } => {
                let response = request(
                    ctx,
                    Request::get(format!("{BASE}/rates"))?.params(&[
                        ("page", &page.to_string()),
                        ("page_size", &page_size.to_string()),
                        ("work_type", "GALGAME"),
                    ]),
                )
                .await?;
                let meta = &response["meta"];
                Ok(json!({
                    "items": values(&response["items"]),
                    "meta": {
                        "page": meta["page"].as_u64().unwrap_or(u64::from(page)),
                        "page_size": meta["page_size"].as_u64().unwrap_or(u64::from(page_size)),
                        "total_pages": meta["total_pages"].as_u64().unwrap_or_default(),
                        "total_items": meta["total_items"].as_u64().unwrap_or_default(),
                    },
                }))
            }
            Self::UpdateWorkRate { id, payload } => {
                let url = format!("{BASE}/rates/galgames/{}", numeric_id(&id)?);
                request(ctx, Request::put(url, payload)?).await?;
                Ok(json!(true))
            }
        }
    }
}

async fn request(ctx: &Context<'_>, request: Request) -> Result<Value> {
    let mut reply = ctx.json(request.bearer(ctx.token)).await?;
    Ok(match reply.get_mut("data") {
        Some(data) => data.take(),
        None => reply,
    })
}
