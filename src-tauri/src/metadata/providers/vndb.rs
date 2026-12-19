use async_trait::async_trait;
use serde_json::{Map, Value, json};

use super::super::provider::{
    Context, Draft, SearchProvider, Source, field, member, required_id, round_decimal, values,
};
use super::super::transport::{Error, Request, Result};

pub(crate) struct Vndb;
const URL: &str = "https://api.vndb.org/kana/vn";
const FIELDS: &str = "id, titles.title, titles.lang, titles.main, aliases, image.url, released, rating, tags.name,tags.rating,tags.spoiler,description,developers.name,length_minutes";

pub(super) const BATCH_FIELDS: &str = "id,titles{title,lang,main},aliases,image{url},released,rating,tags{name,rating,spoiler},description,developers{name},length_minutes";

pub(super) fn draft(item: &Value, spoiler_level: u8) -> Result<Draft> {
    let id = required_id(&item["id"])?;
    let titles = values(&item["titles"]);
    let name = titles
        .iter()
        .find(|title| title["main"] == true)
        .or(titles.first())
        .and_then(|title| title["title"].as_str())
        .unwrap_or_default();
    let name_cn = titles
        .iter()
        .find(|title| matches!(title["lang"].as_str(), Some("zh" | "zh-Hans" | "zh-Hant")))
        .and_then(|title| title["title"].as_str())
        .unwrap_or_default();
    let all_titles: Vec<_> = titles
        .iter()
        .filter_map(|title| title["title"].as_str())
        .collect();
    let mut tags = values(&item["tags"])
        .iter()
        .filter(|tag| {
            tag["spoiler"]
                .as_u64()
                .is_some_and(|level| level <= u64::from(spoiler_level))
        })
        .collect::<Vec<_>>();
    tags.sort_by(|left, right| {
        right["rating"]
            .as_f64()
            .unwrap_or_default()
            .total_cmp(&left["rating"].as_f64().unwrap_or_default())
    });
    let tags = tags
        .into_iter()
        .filter_map(|tag| tag["name"].as_str())
        .collect::<Vec<_>>();
    let mut data = json!({
        "name": name,
        "name_cn": name_cn,
        "all_titles": all_titles,
        "aliases": values(&item["aliases"]),
        "tags": tags,
        "score": item["rating"].as_f64().map(|value| round_decimal(value / 10.0, 2)),
        "average_hours": item["length_minutes"].as_f64().map(|value| round_decimal(value / 60.0, 1)),
        "nsfw": !tags.contains(&"No Sexual Content"),
    });
    let fields: &mut Map<String, Value> = data.as_object_mut().expect("固定结构为对象");
    member(
        fields,
        "date",
        item.get("released").filter(|v| !v.is_null()),
    );
    member(fields, "image", item["image"].get("url"));
    member(
        fields,
        "summary",
        item.get("description").filter(|v| !v.is_null()),
    );
    field(
        fields,
        "developer",
        item["developers"].as_array().map(|developers| {
            developers
                .iter()
                .filter_map(|item| item["name"].as_str())
                .collect::<Vec<_>>()
                .join("/")
        }),
    );
    Ok(Draft::new(Source::Vndb, id, std::mem::take(fields)))
}

#[async_trait]
impl SearchProvider for Vndb {
    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>> {
        let response = context.json(Request::post(URL, json!({
            "filters": ["search", "=", query], "fields": FIELDS, "results": limit, "sort": "searchrank"
        }))?).await?;
        values(&response["results"])
            .iter()
            .map(|item| draft(item, context.spoiler_level))
            .collect()
    }

    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft> {
        let id = id.trim().to_ascii_lowercase();
        if !id
            .strip_prefix('v')
            .is_some_and(|tail| !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit()))
        {
            return Err(Error::invalid_id());
        }
        let response = context
            .json(Request::post(
                URL,
                json!({
                    "filters": ["id", "=", id], "fields": FIELDS, "results": 25
                }),
            )?)
            .await?;
        draft(
            values(&response["results"])
                .first()
                .ok_or_else(Error::not_found)?,
            context.spoiler_level,
        )
    }
    async fn get_many(&self, context: &Context<'_>, ids: &[String]) -> Result<Vec<Draft>> {
        let mut results = Vec::new();
        for (index, batch) in ids.chunks(100).enumerate() {
            let filters = std::iter::once(json!("or"))
                .chain(batch.iter().map(|id| json!(["id", "=", id])))
                .collect::<Vec<_>>();
            let request = Request::post(
                URL,
                json!({
                    "filters": filters, "fields": BATCH_FIELDS, "results": batch.len(),
                }),
            )?;
            let response = context.json(request).await.map_err(|error| {
                if error.code == "metadata_rate_limited" {
                    error
                } else {
                    Error::new(
                        "metadata_request_failed",
                        format!("VNDB 第 {} 批详情请求失败", index + 1),
                    )
                }
            })?;
            for item in values(&response["results"]) {
                results.push(draft(item, context.spoiler_level)?);
            }
        }
        Ok(results)
    }
}
