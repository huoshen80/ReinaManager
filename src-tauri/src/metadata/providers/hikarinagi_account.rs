use serde::Deserialize;
use serde_json::{Value, json};

use super::hikarinagi::{BASE, request};
use crate::metadata::provider::{Context, numeric_id, values};
use crate::metadata::transport::{Request, Result};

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
            Self::Profile => request(ctx, Request::get(format!("{BASE}/me"))?).await,
            Self::WorkRate { id } => {
                let url = format!("{BASE}/me/records/galgames/{}", numeric_id(&id)?);
                request(ctx, Request::get(url)?).await
            }
            Self::RatesPage { page, page_size } => {
                let response = request(
                    ctx,
                    Request::get(format!("{BASE}/me/records"))?.params(&[
                        ("page", &page.to_string()),
                        ("page_size", &page_size.to_string()),
                        ("type", "GALGAME"),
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
                let url = format!("{BASE}/me/records/galgames/{}", numeric_id(&id)?);
                request(ctx, Request::patch(url, payload)?).await?;
                Ok(json!(true))
            }
        }
    }
}
