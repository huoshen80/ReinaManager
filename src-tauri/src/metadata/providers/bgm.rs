use async_trait::async_trait;
use serde_json::{Map, Value, json};

use super::super::provider::{
    Context, Draft, SearchProvider, Source, field, member, numeric_id, required_id, unique_names,
    values,
};
use super::super::transport::{Error, Request, Result};

pub(crate) struct Bgm;
const BASE: &str = "https://api.bgm.tv/v0";
const FILTERED_LABELS: &[&str] = &["台独", "港独", "藏独", "分裂", "反华", "辱华"];
const DEVELOPER_KEYS: &[&str] = &["开发", "游戏开发商", "开发商"];

fn draft(item: &Value) -> Result<Draft> {
    let id = required_id(&item["id"])?;
    let mut data = Map::new();
    for key in ["name", "name_cn", "summary", "date", "nsfw"] {
        member(&mut data, key, item.get(key));
    }
    member(&mut data, "image", item["images"].get("large"));
    for key in ["rank", "score"] {
        member(&mut data, key, item["rating"].get(key));
    }
    let info = values(&item["infobox"]);
    let aliases = info
        .iter()
        .find(|item| item["key"] == "别名")
        .map(|item| &item["value"]);
    let aliases = match aliases {
        Some(Value::String(value)) => vec![value.as_str()],
        Some(Value::Array(values)) => values
            .iter()
            .filter_map(|item| item.as_str().or_else(|| item["v"].as_str()))
            .collect(),
        _ => Vec::new(),
    };
    data.insert("aliases".into(), json!(aliases));
    let tags: Vec<_> = values(&item["tags"])
        .iter()
        .filter(|tag| tag["total_count"].as_i64() != Some(1))
        .filter_map(|tag| tag["name"].as_str())
        .filter(|name| !FILTERED_LABELS.iter().any(|keyword| name.contains(keyword)))
        .collect();
    data.insert("tags".into(), json!(tags));
    let developers = unique_names(
        info.iter()
            .filter(|item| {
                item["key"]
                    .as_str()
                    .is_some_and(|key| DEVELOPER_KEYS.contains(&key))
            })
            .filter_map(|item| item["value"].as_str())
            .flat_map(|value| value.split(['、', '×'])),
    );
    field(
        &mut data,
        "developer",
        (!developers.is_empty()).then(|| developers.join("/")),
    );
    Ok(Draft::new(Source::Bgm, id, data))
}

#[async_trait]
impl SearchProvider for Bgm {
    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>> {
        let body = json!({"keyword": query.trim(), "filter": {"type": [4]}});
        let request = Request::post(format!("{BASE}/search/subjects"), body)?
            .params(&[("limit", &limit.to_string())])
            .bearer(context.token);
        let response = context.json(request).await?;
        values(&response["data"]).iter().map(draft).collect()
    }

    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft> {
        let id = numeric_id(id)?;
        let request = Request::get(format!("{BASE}/subjects/{id}"))?.bearer(context.token);
        draft(&context.json(request).await?)
    }
    async fn get_many(&self, context: &Context<'_>, ids: &[String]) -> Result<Vec<Draft>> {
        let mut results = Vec::new();
        let mut failed = false;
        for id in ids {
            match self.get(context, id).await {
                Ok(draft) => results.push(draft),
                Err(error) if error.code == "metadata_not_found" => {}
                Err(error) if matches!(error.status, Some(401 | 429)) => return Err(error),
                Err(_) => failed = true,
            }
        }
        if failed && results.is_empty() {
            return Err(Error::new(
                "metadata_request_failed",
                "Bangumi 批量详情请求失败",
            ));
        }
        Ok(results)
    }
}
