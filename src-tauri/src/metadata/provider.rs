use std::collections::HashMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::transport::{Error, Request, Result, Transport};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Source {
    Bgm,
    Vndb,
    Hikarinagi,
    Ymgal,
    Kun,
    Dlsite,
    Erogamescape,
}

impl Source {
    pub(crate) const ALL: [Self; 7] = [
        Self::Bgm,
        Self::Vndb,
        Self::Hikarinagi,
        Self::Ymgal,
        Self::Kun,
        Self::Dlsite,
        Self::Erogamescape,
    ];

    pub(crate) const fn oauth(self) -> Option<crate::entity::user::OAuthProvider> {
        use crate::entity::user::OAuthProvider;
        match self {
            Self::Bgm => Some(OAuthProvider::Bgm),
            Self::Hikarinagi => Some(OAuthProvider::Hikarinagi),
            Self::Kun => Some(OAuthProvider::Nextmoe),
            _ => None,
        }
    }
}

pub(crate) type Record = reina_metadata::Record<Source>;
pub(crate) type TagOrigin = reina_metadata::tags::TagOrigin<Source>;

#[derive(Debug, Default, Serialize)]
pub(crate) struct SteamMatches {
    pub ids: Vec<String>,
    pub incomplete: bool,
}

impl SteamMatches {
    pub fn add(&mut self, id: String) {
        if !self.ids.contains(&id) {
            self.ids.push(id);
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SteamMatch {
    Exact,
    Candidate,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    pub id_type: Source,
    pub sources: Vec<Record>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam_match: Option<SteamMatch>,
    #[serde(default, skip_serializing)]
    pub tag_origins: Vec<TagOrigin>,
}

impl Draft {
    pub fn new(source: Source, external_id: String, data: Map<String, Value>) -> Self {
        Self {
            id_type: source,
            steam_match: None,
            tag_origins: Vec::new(),
            sources: vec![Record {
                source,
                external_id,
                data: Value::Object(data),
            }],
        }
    }

    pub fn associate(&mut self, source: Source, external_id: String) {
        self.sources.push(Record {
            source,
            external_id,
            data: Value::Null,
        });
    }
}

pub(crate) struct Context<'a> {
    pub transport: &'a dyn Transport,
    pub token: Option<&'a str>,
    pub language: &'a str,
    pub spoiler_level: u8,
    pub references_only: bool,
}

impl Context<'_> {
    pub async fn json(&self, request: Request) -> Result<Value> {
        let request = if request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("accept"))
        {
            request
        } else {
            request.header("Accept", "application/json")
        };
        let reply = self.transport.send(request).await?;
        if reply.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&reply).map_err(|error| Error::parse(error.to_string()))
    }
}

#[async_trait]
pub(crate) trait SearchProvider: Sync {
    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>>;
    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft>;
    async fn lookup_ids(
        &self,
        _ctx: &Context<'_>,
        _source: Source,
        _ids: &[String],
    ) -> Result<HashMap<String, Vec<String>>> {
        Err(Error::new(
            "metadata_operation_invalid",
            "来源不支持外部作品编号反查",
        ))
    }
    async fn steam_ids(
        &self,
        _ctx: &Context<'_>,
        _ids: &[u32],
    ) -> Result<HashMap<u32, SteamMatches>> {
        Ok(HashMap::new())
    }

    async fn steam_candidates(
        &self,
        ctx: &Context<'_>,
        ids: &[String],
        kind: SteamMatch,
    ) -> Result<Vec<Draft>> {
        let mut drafts = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for id in ids {
            let mut draft = match self.get(ctx, id).await {
                Ok(draft) => draft,
                Err(e) if e.status == Some(404) || e.code == "metadata_not_found" => continue,
                Err(e) => return Err(e),
            };
            // 旧 ID 可能已合并，按实际返回的作品去重。
            if let Some(primary) = draft
                .sources
                .iter()
                .find(|r| r.source == draft.id_type && r.data.is_object())
                && seen.insert(primary.external_id.clone())
            {
                draft.steam_match = Some(kind);
                drafts.push(draft);
            }
        }
        Ok(drafts)
    }

    async fn search_with_steam(
        &self,
        ctx: &Context<'_>,
        query: &str,
        limit: u32,
        app: Option<u32>,
    ) -> Result<Vec<Draft>> {
        if let Some(app) = app
            && let Some(matches) = self.steam_ids(ctx, &[app]).await?.remove(&app)
        {
            let kind = if matches.ids.len() == 1 && !matches.incomplete {
                SteamMatch::Exact
            } else {
                SteamMatch::Candidate
            };
            let drafts = self.steam_candidates(ctx, &matches.ids, kind).await?;
            if !drafts.is_empty() {
                return Ok(drafts);
            }
        }
        self.search(ctx, query, limit).await
    }

    async fn get_many(&self, _context: &Context<'_>, _ids: &[String]) -> Result<Vec<Draft>> {
        Err(Error::new(
            "metadata_operation_invalid",
            "来源不支持批量元数据请求",
        ))
    }
}

pub(crate) fn registry(source: Source) -> &'static dyn SearchProvider {
    use super::providers::*;
    match source {
        Source::Bgm => &bgm::Bgm,
        Source::Vndb => &vndb::Vndb,
        Source::Hikarinagi => &hikarinagi::Hikarinagi,
        Source::Ymgal => &ymgal::YMGAL,
        Source::Kun => &nextmoe::NextMoe,
        Source::Dlsite => &dlsite::Dlsite,
        Source::Erogamescape => &erogamescape::ErogameScape,
    }
}

pub(crate) fn values(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub(crate) fn member(obj: &mut Map<String, Value>, key: &str, value: Option<&Value>) {
    if let Some(value) = value {
        obj.insert(key.into(), value.clone());
    }
}

pub(crate) fn field<T: Serialize>(obj: &mut Map<String, Value>, key: &str, value: Option<T>) {
    if let Some(value) = value {
        obj.insert(key.into(), serde_json::json!(value));
    }
}

pub(crate) fn trimmed(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

pub(crate) fn numeric_id(id: &str) -> Result<&str> {
    let id = id.trim();
    if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(Error::invalid_id())
    }
}

pub(super) fn validate_lookup_id(source: Source, id: &str) -> Result<()> {
    let number = match source {
        Source::Bgm => id,
        Source::Vndb => id.strip_prefix('v').ok_or_else(Error::invalid_id)?,
        _ => return Err(Error::invalid_id()),
    };
    if number.starts_with('0')
        || !number.bytes().all(|c| c.is_ascii_digit())
        || number.parse::<u64>().is_err()
    {
        return Err(Error::invalid_id());
    }
    Ok(())
}

pub(crate) fn required_id(value: &Value) -> Result<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            value
                .as_u64()
                .filter(|id| *id != 0)
                .map(|id| id.to_string())
        })
        .filter(|id| !id.is_empty())
        .ok_or_else(Error::not_found)
}

pub(crate) fn unique_names<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = std::collections::HashSet::new();
    values
        .into_iter()
        .map(str::trim)
        .filter(|name| !name.is_empty() && seen.insert(*name))
        .collect()
}

// 与旧前端的 toFixed 保持同样的十进制舍入，准确区分二进制浮点恰好半格和略低于半格。
pub(crate) fn round_decimal(value: f64, places: i32) -> f64 {
    let scale = 10_f64.powi(places);
    let magnitude = value.abs();
    let whole = (magnitude * scale).floor();
    let remainder = magnitude.mul_add(scale, -whole);
    ((whole + if remainder >= 0.5 { 1.0 } else { 0.0 }) / scale).copysign(value)
}
