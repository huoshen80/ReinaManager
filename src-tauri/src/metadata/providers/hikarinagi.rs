use async_trait::async_trait;
use serde_json::{Map, Value};

use super::super::provider::{
    Context, Draft, SearchProvider, Source, field, member, numeric_id, required_id, trimmed, values,
};
use super::super::transport::{Request, Result};

pub(crate) struct Hikarinagi;
const BASE: &str = "https://api.hikarinagi.org/v3";

fn date(value: &Value) -> Option<&str> {
    trimmed(value).and_then(|text| text.split('T').next())
}

#[async_trait]
impl SearchProvider for Hikarinagi {
    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>> {
        let response = context
            .json(
                Request::get(format!("{BASE}/search"))?
                    .params(&[
                        ("q", query.trim()),
                        ("types", "galgame"),
                        ("page", "1"),
                        ("page_size", &limit.to_string()),
                    ])
                    .bearer(context.token),
            )
            .await?;
        let result = response.get("data").unwrap_or(&response);
        values(&result["items"])
            .iter()
            .filter(|item| item["type"] == "galgame")
            .filter_map(|item| {
                let id = required_id(&item["id"]).ok()?;
                let mut data = Map::new();
                member(&mut data, "image", item["cover"].get("url"));
                field(&mut data, "name", trimmed(&item["title"]));
                field(&mut data, "developer", trimmed(&item["developer"]));
                field(&mut data, "date", date(&item["subtitle"]));
                Some(Ok(Draft::new(Source::Hikarinagi, id, data)))
            })
            .collect()
    }

    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft> {
        let id = numeric_id(id)?;
        let response = context
            .json(Request::get(format!("{BASE}/galgames/{id}"))?.bearer(context.token))
            .await?;
        let item = response.get("data").unwrap_or(&response);
        let id = required_id(&item["id"])?;
        let mut data = Map::new();
        member(
            &mut data,
            "image",
            item["covers"].get(0).and_then(|cover| cover.get("url")),
        );
        field(&mut data, "name", trimmed(&item["origin_title"]));
        field(&mut data, "name_cn", trimmed(&item["trans_title"]));
        member(&mut data, "aliases", item.get("aliases"));
        let original = trimmed(&item["origin_intro"]);
        let translated = trimmed(&item["trans_intro"]);
        let language = context.language.to_ascii_lowercase();
        let chinese = language == "zh" || language.starts_with("zh-");
        field(
            &mut data,
            "summary",
            if chinese {
                translated.or(original)
            } else {
                original.or(translated)
            },
        );
        field(
            &mut data,
            "tags",
            item["tags"].as_array().map(|tags| {
                tags.iter()
                    .filter_map(|tag| tag["name"].as_str().filter(|name| !name.is_empty()))
                    .collect::<Vec<_>>()
            }),
        );
        member(&mut data, "score", item["rating"].get("score"));
        member(&mut data, "nsfw", item.get("nsfw"));
        field(&mut data, "date", date(&item["release_date"]));
        field(&mut data, "developer", trimmed(&item["developer"]));
        let mut draft = Draft::new(Source::Hikarinagi, id, data);
        let external = &item["external_source"];
        if let Some(id) = trimmed(&external["bangumi"]).and_then(|id| numeric_id(id).ok()) {
            draft.associate(Source::Bgm, id.into());
        }
        if let Some(id) = trimmed(&external["vndb"]).map(str::to_ascii_lowercase)
            && id
                .strip_prefix('v')
                .is_some_and(|tail| numeric_id(tail).is_ok())
        {
            draft.associate(Source::Vndb, id);
        }
        Ok(draft)
    }
}
