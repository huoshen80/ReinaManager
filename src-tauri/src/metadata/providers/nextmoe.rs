use std::collections::HashMap;

use async_trait::async_trait;
use chrono::NaiveDate;
use serde_json::{Map, Value};

use super::dlsite::normalize_id as dlsite_id;
use crate::metadata::provider::{
    Context, Draft, SearchProvider, Source, SteamMatches, TagOrigin, field, numeric_id,
    required_id, round_decimal, trimmed, unique_names, values,
};
use crate::metadata::transport::{Error, Request, Result};

const BASE: &str = "https://api.nextmoe.dev/v2/catalog/works";
const SEARCH_FIELDS: &str =
    "medium,display_name,latin,localized,olang,content_rating,content_limit,cover,titles,companies";
const DETAIL_FIELDS: &str = "medium,display_name,latin,localized,olang,content_rating,content_limit,cover,titles,refs,intros,companies,ratings,tags,playtimes,releases";
const DETAIL_INCLUDE: &str = "titles,refs,intros,companies,ratings,tags,playtimes,releases";
const SOURCE: Source = Source::Kun;

pub(crate) struct NextMoe;

fn is_game(work: &Value) -> bool {
    matches!(work["medium"].as_str(), Some("galgame" | "doujin_game"))
}

fn source(key: &str) -> Option<Source> {
    match key {
        "bangumi" => Some(Source::Bgm),
        "vndb" => Some(Source::Vndb),
        "dlsite" => Some(Source::Dlsite),
        "erogamescape" => Some(Source::Erogamescape),
        _ => None,
    }
}

fn reference_id(source: Source, id: &str) -> Option<String> {
    let id = id.trim();
    match source {
        Source::Vndb => {
            let id = id.to_ascii_lowercase();
            numeric_id(id.strip_prefix('v')?).ok()?;
            Some(id)
        }
        Source::Dlsite => {
            let id = id.to_ascii_uppercase();
            numeric_id(id.strip_prefix("RJ").or_else(|| id.strip_prefix("VJ"))?).ok()?;
            dlsite_id(&id)
        }
        Source::Bgm | Source::Erogamescape => Some(numeric_id(id).ok()?.to_owned()),
        _ => None,
    }
}

fn add_references(draft: &mut Draft, work: &Value) {
    let mut references: Vec<(Source, Option<String>)> = Vec::new();
    for (source, id) in values(&work["refs"]).iter().filter_map(|row| {
        let source = source(row["source"].as_str()?)?;
        Some((source, reference_id(source, row["external_id"].as_str()?)?))
    }) {
        match references
            .iter_mut()
            .find(|(existing, _)| *existing == source)
        {
            Some((_, existing)) if existing.as_ref() != Some(&id) => *existing = None,
            Some(_) => {}
            None => references.push((source, Some(id))),
        }
    }
    for (source, id) in references {
        if let Some(id) = id {
            draft.associate(source, id);
        }
    }
}

fn spoiler_name(level: u8) -> &'static str {
    match level {
        0 => "none",
        1 => "minor",
        _ => "major",
    }
}

fn release_date(work: &Value) -> Option<&str> {
    values(&work["releases"])
        .iter()
        .filter(|release| {
            matches!(
                release["release_kind"].as_str(),
                Some("default" | "digital" | "physical")
            )
        })
        .filter_map(|release| release["date"].as_str())
        .filter(|date| {
            NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .is_ok_and(|parsed| parsed.format("%Y-%m-%d").to_string() == *date)
        })
        .min()
}

fn average_hours(work: &Value) -> Option<f64> {
    let playtimes = values(&work["playtimes"]);
    let mut selected = None;
    for source in ["vndb", "erogamescape", "nextmoe"] {
        for item in playtimes.iter().filter(|item| item["source"] == source) {
            let Some(minutes) = item["minutes"].as_f64().filter(|minutes| *minutes > 0.0) else {
                continue;
            };
            let votes = item["vote_count"].as_f64().unwrap_or_default().max(0.0);
            if selected.is_none_or(|(_, count)| votes > count) {
                selected = Some((minutes, votes));
            }
        }
    }
    selected.map(|(minutes, _)| round_decimal(minutes / 60.0, 1))
}

fn visible_tags(work: &Value, spoiler_level: u8) -> impl Iterator<Item = TagOrigin> + '_ {
    values(&work["tags"]).iter().filter_map(move |tag| {
        let level = match tag["spoiler"].as_str() {
            Some("none") => 0,
            Some("minor") => 1,
            Some("major") => 2,
            _ => return None,
        };
        if tag["tier"] == "hidden" || level > spoiler_level {
            return None;
        }
        Some(TagOrigin {
            source: tag["source"].as_str().and_then(source),
            name: trimmed(&tag["display_name"])?.to_owned(),
        })
    })
}

fn display_fields(work: &Value, tag_origins: &[TagOrigin]) -> Map<String, Value> {
    let titles = values(&work["titles"]);
    let localized = work["localized"].as_object();
    let language = work["olang"].as_str().unwrap_or_default();
    let original = titles
        .iter()
        .filter(|row| {
            row["lang"]
                .as_str()
                .is_some_and(|lang| lang.eq_ignore_ascii_case(language))
                && row["title_kind"] == "official"
                && row["is_machine"] != true
        })
        .find_map(|row| trimmed(&row["title"]))
        .or_else(|| {
            localized?.iter().find_map(|(lang, row)| {
                (lang.eq_ignore_ascii_case(language) && row["is_machine"] != true)
                    .then(|| trimmed(&row["value"]))
                    .flatten()
            })
        })
        .or_else(|| work["display_name"].as_str());
    let localized_title = |lang| {
        work["localized"][lang]["value"]
            .as_str()
            .filter(|text| !text.is_empty())
    };
    let chinese = localized_title("zh-Hans")
        .or_else(|| {
            titles
                .iter()
                .find(|title| {
                    title["lang"].as_str().is_some_and(|lang| {
                        ["zh", "zh-Hans", "zh-CN"]
                            .iter()
                            .any(|candidate| lang.eq_ignore_ascii_case(candidate))
                    })
                })
                .and_then(|title| title["title"].as_str())
                .filter(|text| !text.is_empty())
        })
        .or_else(|| localized_title("zh-Hant"))
        .or_else(|| {
            titles
                .iter()
                .find(|title| is_chinese(&title["lang"]))
                .and_then(|title| title["title"].as_str())
        });
    let summary = values(&work["intros"])
        .iter()
        .filter(|row| trimmed(&row["value"]).is_some())
        .min_by_key(
            |row| match (is_chinese(&row["lang"]), row["is_machine"] == true) {
                (true, false) => 0,
                (true, true) => 1,
                (false, false) if row["lang"] == language => 2,
                (false, false) => 3,
                (false, true) => 4,
            },
        )
        .and_then(|row| row["value"].as_str());
    let developers = unique_names(
        values(&work["companies"])
            .iter()
            .filter(|company| company["attribution_role"] == "developer")
            .filter_map(|company| company["display_name"].as_str()),
    );
    let all_titles = unique_names(
        [&work["display_name"], &work["latin"]]
            .into_iter()
            .chain(
                localized
                    .into_iter()
                    .flat_map(|rows| rows.values().map(|row| &row["value"])),
            )
            .chain(titles.iter().flat_map(|row| [&row["title"], &row["latin"]]))
            .filter_map(Value::as_str),
    );
    let aliases = all_titles
        .iter()
        .copied()
        .filter(|title| Some(*title) != original && Some(*title) != chinese)
        .collect::<Vec<_>>();
    let rating = values(&work["ratings"])
        .iter()
        .find(|row| row["source"] == "nextmoe")
        .and_then(|row| row["score"].as_f64());
    let tags = unique_names(tag_origins.iter().map(|tag| tag.name.as_str()));
    let mut data = Map::new();
    field(&mut data, "name", original);
    field(&mut data, "name_cn", chinese);
    field(&mut data, "image", work["cover"]["url"].as_str());
    field(&mut data, "summary", summary);
    field(
        &mut data,
        "developer",
        (!developers.is_empty()).then(|| developers.join("/")),
    );
    field(&mut data, "date", release_date(work));
    field(
        &mut data,
        "nsfw",
        Some(work["content_rating"] == "r18" || work["content_limit"] == "nsfw"),
    );
    field(&mut data, "all_titles", Some(all_titles));
    field(&mut data, "aliases", Some(aliases));
    field(&mut data, "tags", Some(tags));
    field(&mut data, "score", rating);
    field(&mut data, "average_hours", average_hours(work));
    data
}

fn is_chinese(language: &Value) -> bool {
    language
        .as_str()
        .and_then(|text| text.get(..2))
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("zh"))
}

fn draft(work: &Value, spoiler: u8, references_only: bool) -> Result<Draft> {
    let id = required_id(&work["id"])?;
    let mut draft = if references_only {
        let mut draft = Draft {
            id_type: SOURCE,
            steam_match: None,
            sources: Vec::new(),
            tag_origins: Vec::new(),
        };
        draft.associate(SOURCE, id);
        draft
    } else {
        let tags = visible_tags(work, spoiler).collect::<Vec<_>>();
        let mut draft = Draft::new(SOURCE, id, display_fields(work, &tags));
        draft.tag_origins = tags;
        draft
    };
    add_references(&mut draft, work);
    Ok(draft)
}

fn merged_id(error: &Error) -> Option<&str> {
    let body = error.body.as_ref()?;
    if error.status != Some(404) || body["code"] != "ENTITY_MERGED" || body["object"] != "work" {
        return None;
    }
    let id = body["current_id"].as_str()?;
    (!id.starts_with('0') && numeric_id(id).ok() == Some(id)).then_some(id)
}

async fn lookup_refs(
    ctx: &Context<'_>,
    site: &str,
    ids: &[impl std::fmt::Display],
) -> Result<Value> {
    let refs = ids
        .iter()
        .map(|id| format!("{site}:{id}"))
        .collect::<Vec<_>>()
        .join(",");
    ctx.json(
        Request::get(BASE)?
            .params(&[
                ("refs", refs.as_str()),
                ("nsfw", "true"),
                ("include", "refs"),
                ("fields", "medium,refs"),
            ])
            .bearer(ctx.token),
    )
    .await
}

fn work_id(work: &Value) -> Option<&str> {
    trimmed(&work["id"]).filter(|id| !id.starts_with('0') && numeric_id(id).is_ok())
}

#[async_trait]
impl SearchProvider for NextMoe {
    async fn lookup_ids(
        &self,
        ctx: &Context<'_>,
        source: Source,
        ids: &[String],
    ) -> Result<HashMap<String, Vec<String>>> {
        let site = match source {
            Source::Bgm => "bangumi",
            Source::Vndb => "vndb",
            _ => return Err(Error::invalid_id()),
        };
        let mut result = HashMap::new();
        for batch in ids.chunks(100) {
            let reply = lookup_refs(ctx, site, batch).await?;
            let items = reply["items"]
                .as_array()
                .ok_or_else(|| Error::parse("Kungal 响应缺少 items"))?;
            let mut groups: HashMap<_, _> =
                batch.iter().cloned().map(|id| (id, Vec::new())).collect();
            for work in items.iter().filter(|work| is_game(work)) {
                for row in values(&work["refs"]).iter().filter(|r| r["source"] == site) {
                    let Some(matches) = row["external_id"]
                        .as_str()
                        .and_then(|id| groups.get_mut(id))
                    else {
                        continue;
                    };
                    let value = work_id(work)
                        .ok_or_else(|| Error::parse("Kungal 返回了无效的作品编号"))?
                        .to_owned();
                    if !matches.contains(&value) {
                        matches.push(value);
                    }
                }
            }
            result.extend(groups);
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
        let mut matches = HashMap::<u32, SteamMatches>::new();
        for batch in ids.chunks(100) {
            let reply = match lookup_refs(ctx, "steam", batch).await {
                Ok(reply) => reply,
                Err(error) if matches!(error.status, Some(404 | 500..=599)) => continue,
                Err(error) => return Err(error),
            };
            // 同一作品可对应多个 AppID，返回顺序与请求无关；多部作品共用的编号保留全部候选。
            for work in values(&reply["items"]).iter().filter(|work| is_game(work)) {
                let Some(id) = work_id(work) else {
                    continue;
                };
                for app in values(&work["refs"])
                    .iter()
                    .filter(|r| r["source"] == "steam")
                    .filter_map(|r| trimmed(&r["external_id"])?.parse::<u32>().ok())
                    .filter(|app| batch.contains(app))
                {
                    matches.entry(app).or_default().add(id.to_owned());
                }
            }
        }
        Ok(matches)
    }

    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 100).to_string();
        let reply = context
            .json(
                Request::get(BASE)?
                    .params(&[
                        ("q", query),
                        ("nsfw", "true"),
                        ("limit", &limit),
                        ("include", "titles,companies"),
                        ("fields", SEARCH_FIELDS),
                    ])
                    .bearer(context.token),
            )
            .await?;
        values(&reply["items"])
            .iter()
            .filter(|work| is_game(work))
            .map(|work| draft(work, 0, false))
            .collect()
    }

    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft> {
        if numeric_id(id)? != id {
            return Err(Error::invalid_id());
        }
        let mut id = id.to_owned();
        let mut seen = std::collections::HashSet::from([id.clone()]);
        let (include, fields) = if context.references_only {
            ("refs", "medium,refs")
        } else {
            (DETAIL_INCLUDE, DETAIL_FIELDS)
        };
        // 合并跳转只接受规范作品 ID，避免循环或访问其他端点。
        loop {
            let request = Request::get(format!("{BASE}/{id}"))?
                .params(&[
                    ("include", include),
                    ("fields", fields),
                    ("nsfw", "true"),
                    ("spoiler", spoiler_name(context.spoiler_level)),
                ])
                .bearer(context.token);
            match context.json(request).await {
                Ok(work) if work["object"] == "work" && is_game(&work) => {
                    return draft(&work, context.spoiler_level, context.references_only);
                }
                Ok(_) => return Err(Error::not_found()),
                Err(error) => {
                    let Some(next) = merged_id(&error)
                        .filter(|next| seen.len() <= 3 && seen.insert((*next).to_owned()))
                    else {
                        return Err(error);
                    };
                    id = next.to_owned();
                }
            }
        }
    }
    async fn get_many(&self, context: &Context<'_>, ids: &[String]) -> Result<Vec<Draft>> {
        for id in ids {
            if numeric_id(id)? != id {
                return Err(Error::invalid_id());
            }
        }
        let mut results = Vec::new();
        for batch in ids.chunks(100) {
            let reply = context
                .json(
                    Request::get(BASE)?
                        .params(&[
                            ("ids", &batch.join(",")),
                            ("nsfw", "true"),
                            ("include", "titles,companies,refs"),
                        ])
                        .bearer(context.token),
                )
                .await?;
            for work in values(&reply["items"]).iter().filter(|work| is_game(work)) {
                results.push(draft(work, 0, false)?);
            }
        }
        Ok(results)
    }
}
