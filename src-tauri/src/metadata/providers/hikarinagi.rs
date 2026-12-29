use async_trait::async_trait;
use serde_json::{Map, Value};
use std::collections::HashMap;

use crate::metadata::provider::{
    Context, Draft, SearchProvider, Source, SteamMatches, field, numeric_id, required_id, trimmed,
    unique_names, values,
};
use crate::metadata::transport::{Error, Request, Result};

pub(crate) struct Hikarinagi;
pub(super) const BASE: &str = "https://api.hikarinagi.org/v4";

pub(super) async fn request(ctx: &Context<'_>, request: Request) -> Result<Value> {
    let saving = request.method.as_str() == "PATCH";
    let mut reply = ctx
        .json(request.bearer(ctx.token))
        .await
        .map_err(|mut error| {
            let code = error
                .body
                .as_deref()
                .and_then(|b| b["error"]["code"].as_str());
            match (error.status, code) {
                (Some(403), Some("AUTH_FORBIDDEN")) => {
                    error.code = "hikarinagi_scope_required";
                    error.message = "Hikarinagi 授权缺少所需权限".into();
                }
                (Some(403), Some("USER_BANNED")) => {
                    error.code = "hikarinagi_user_banned";
                    error.message = "Hikarinagi 账号已停用或被封禁".into();
                }
                (Some(422), Some("COMMON_VALIDATION_FAILED")) if saving => {
                    error.code = "hikarinagi_validation_failed";
                    error.message = "Hikarinagi 请求参数无效".into();
                }
                _ => {}
            }
            error
        })?;
    reply
        .get_mut("data")
        .map(Value::take)
        .ok_or_else(|| Error::parse("Hikarinagi 响应缺少 data"))
}

fn summary(item: &Value, makers: &str, date: &str, cover: &Value) -> Map<String, Value> {
    let mut data = Map::new();
    field(&mut data, "image", trimmed(&cover["url"]));
    field(&mut data, "name", trimmed(&item["title"]["original"]));
    field(&mut data, "name_cn", trimmed(&item["title"]["chinese"]));
    field(&mut data, "date", trimmed(&item[date]["date"]));
    field(&mut data, "nsfw", item["nsfw"].as_bool());
    let names = unique_names(
        values(&item[makers])
            .iter()
            .filter_map(|m| trimmed(&m["name"])),
    );
    if !names.is_empty() {
        field(&mut data, "developer", Some(names.join("/")));
    }
    data
}

fn add_references(draft: &mut Draft, ids: &Value) {
    for (site, source) in [("BANGUMI", Source::Bgm), ("VNDB", Source::Vndb)] {
        let mut ids = values(ids)
            .iter()
            .filter(|entry| entry["site"] == site)
            .filter_map(|entry| {
                let id = trimmed(&entry["value"])?.to_ascii_lowercase();
                numeric_id(if source == Source::Vndb {
                    id.strip_prefix('v')?
                } else {
                    &id
                })
                .ok()?;
                Some(id)
            });
        if let Some(id) = ids.next()
            && ids.all(|other| other == id)
        {
            draft.associate(source, id);
        }
    }
}

// 合集可能有多个父作品。缺失归属时保留可用候选，但不自动匹配。
fn add_steam_games(games: &mut SteamMatches, item: &Value) {
    for release in values(&item["matches"]) {
        let parents = values(&release["parents"]);
        if release["type"] != "RELEASE" || parents.is_empty() {
            games.incomplete = true;
            continue;
        }
        for parent in parents {
            if parent["type"] == "GALGAME"
                && let Some(id) = parent["id"].as_u64().filter(|id| *id != 0)
            {
                games.add(id.to_string());
            } else {
                games.incomplete = true;
            }
        }
    }
}

fn merged_id(error: &Error) -> Option<String> {
    let detail = &error.body.as_deref()?["error"];
    if error.status != Some(404) || detail["code"] != "WIKI_RESOURCE_MERGED" {
        return None;
    }
    let id = required_id(&detail["details"]["merged_into"]).ok()?;
    numeric_id(&id).ok()?;
    (!id.starts_with('0')).then_some(id)
}

async fn lookup(ctx: &Context<'_>, site: &str, ids: &str, kind: &str) -> Result<Value> {
    request(
        ctx,
        Request::get(format!("{BASE}/lookup"))?.params(&[
            ("site", site),
            ("values", ids),
            ("type", kind),
        ]),
    )
    .await
}

#[async_trait]
impl SearchProvider for Hikarinagi {
    async fn lookup_ids(
        &self,
        ctx: &Context<'_>,
        source: Source,
        ids: &[String],
    ) -> Result<HashMap<String, Vec<String>>> {
        let site = match source {
            Source::Bgm => "BANGUMI",
            Source::Vndb => "VNDB",
            _ => return Err(Error::invalid_id()),
        };
        let mut result = HashMap::new();
        for batch in ids.chunks(50) {
            let reply = lookup(ctx, site, &batch.join(","), "GALGAME").await?;
            for id in batch {
                let hits = values(&reply["items"])
                    .iter()
                    .find(|item| item["value"] == *id)
                    .and_then(|item| item["matches"].as_array())
                    .ok_or_else(|| Error::parse("Hikarinagi 缺少对应编号的查询结果"))?;
                let mut matches = Vec::new();
                for hit in hits.iter().filter(|hit| hit["type"] == "GALGAME") {
                    let value = hit["id"]
                        .as_u64()
                        .filter(|id| *id != 0)
                        .ok_or_else(|| Error::parse("Hikarinagi 返回了无效的作品编号"))?
                        .to_string();
                    if !matches.contains(&value) {
                        matches.push(value);
                    }
                }
                result.insert(id.clone(), matches);
            }
        }
        Ok(result)
    }

    async fn steam_ids(
        &self,
        ctx: &Context<'_>,
        ids: &[u32],
    ) -> Result<HashMap<u32, SteamMatches>> {
        if ids.contains(&0) {
            return Err(Error::invalid_id());
        }
        let mut result = HashMap::new();
        for batch in ids.chunks(50) {
            let codes = batch
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let reply = match lookup(ctx, "STEAM", &codes, "RELEASE").await {
                Ok(reply) => reply,
                // 反查端点暂不可用时，仍允许按原名称搜索；鉴权和限流错误交给上层处理。
                Err(error) if matches!(error.status, Some(404 | 500..=599)) => continue,
                Err(error) => return Err(error),
            };
            for item in values(&reply["items"]) {
                if let Some(app) = trimmed(&item["value"]).and_then(|id| id.parse::<u32>().ok())
                    && batch.contains(&app)
                {
                    add_steam_games(result.entry(app).or_default(), item);
                }
            }
        }
        result.retain(|_, games| !games.ids.is_empty());
        Ok(result)
    }

    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>> {
        let result = request(
            context,
            Request::get(format!("{BASE}/search"))?.params(&[
                ("q", query.trim()),
                ("types", "GALGAME"),
                ("page", "1"),
                ("page_size", &limit.to_string()),
            ]),
        )
        .await?;
        Ok(values(&result["items"])
            .iter()
            .filter(|item| item["type"] == "GALGAME")
            .filter_map(|item| {
                let id = required_id(&item["id"]).ok()?;
                Some(Draft::new(
                    Source::Hikarinagi,
                    id,
                    summary(item, "makers", "date", &item["cover"]),
                ))
            })
            .collect())
    }

    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft> {
        let mut id = numeric_id(id)?.to_owned();
        let mut seen = vec![id.clone()];
        let item = loop {
            match request(context, Request::get(format!("{BASE}/galgames/{id}"))?).await {
                Ok(item) => break item,
                Err(error) => {
                    let Some(next) =
                        merged_id(&error).filter(|n| seen.len() <= 3 && !seen.contains(n))
                    else {
                        return Err(error);
                    };
                    seen.push(next.clone());
                    id = next;
                }
            }
        };
        let id = required_id(&item["id"])?;
        let mut data = summary(&item, "developers", "release", &item["covers"][0]);
        let english = trimmed(&item["title"]["english"]);
        field(&mut data, "all_titles", english.map(|title| [title]));
        let aliases = unique_names(
            values(&item["aliases"])
                .iter()
                .filter_map(trimmed)
                .filter(|alias| Some(*alias) != english),
        );
        field(&mut data, "aliases", Some(aliases));
        let original = trimmed(&item["intro"]["original"]);
        let translated = trimmed(&item["intro"]["chinese"]);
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
            Some(
                values(&item["tags"])
                    .iter()
                    .filter_map(|tag| trimmed(&tag["name"]))
                    .collect::<Vec<_>>(),
            ),
        );
        field(&mut data, "score", item["rating"]["average"].as_number());
        let mut draft = Draft::new(Source::Hikarinagi, id, data);
        add_references(&mut draft, &item["external_ids"]);
        Ok(draft)
    }
}
