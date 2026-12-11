use async_trait::async_trait;
use serde_json::{Map, Value};
use tokio::sync::Mutex;

use super::super::provider::{
    Context, Draft, SearchProvider, Source, field, member, numeric_id, required_id, values,
};
use super::super::transport::{Error, Request, Result};

pub(crate) static YMGAL: Ymgal = Ymgal {
    token: Mutex::const_new(None),
};
pub(crate) struct Ymgal {
    token: Mutex<Option<String>>,
}
const BASE: &str = "https://www.ymgal.games";

impl Ymgal {
    async fn api(
        &self,
        context: &Context<'_>,
        path: &str,
        params: &[(&str, &str)],
    ) -> Result<Value> {
        for attempt in 0..=2 {
            let credential = {
                let mut cached = self.token.lock().await;
                if cached.is_none() {
                    let response = context
                        .json(Request::get(format!("{BASE}/oauth/token"))?.params(&[
                            ("grant_type", "client_credentials"),
                            ("client_id", "ymgal"),
                            ("client_secret", "luna0327"),
                            ("scope", "public"),
                        ]))
                        .await?;
                    *cached = Some(
                        response["access_token"]
                            .as_str()
                            .ok_or_else(|| Error::parse("YMGal 返回的凭据无效"))?
                            .to_owned(),
                    );
                }
                cached.clone()
            };
            let response = context
                .json(
                    Request::get(format!("{BASE}{path}"))?
                        .params(params)
                        .bearer(credential.as_deref())
                        .header("Accept", "application/json;charset=utf-8")
                        .header("version", "1"),
                )
                .await;
            match response {
                Ok(reply) if reply["success"] == true && reply["code"] == 0 => {
                    return reply
                        .get("data")
                        .filter(|data| !data.is_null())
                        .cloned()
                        .ok_or_else(|| {
                            Error::new("metadata_request_failed", "YMGal 未返回有效数据")
                        });
                }
                Ok(reply) if attempt < 2 && matches!(reply["code"].as_u64(), Some(401 | 403)) => {}
                Err(error) if attempt < 2 && matches!(error.status, Some(401 | 403)) => {}
                Ok(reply) => {
                    return Err(Error::new(
                        "metadata_request_failed",
                        reply["msg"].as_str().unwrap_or("YMGal 请求失败"),
                    ));
                }
                Err(error) => return Err(error),
            }
            let mut cached = self.token.lock().await;
            if *cached == credential {
                *cached = None;
            }
        }
        Err(Error::new("metadata_request_failed", "YMGal 登录刷新失败"))
    }
}

fn base_data(item: &Value) -> Map<String, Value> {
    let mut data = Map::new();
    for (key, field) in [
        ("date", "releaseDate"),
        ("image", "mainImg"),
        ("name", "name"),
        ("name_cn", "chineseName"),
    ] {
        member(&mut data, key, item.get(field).filter(|v| !v.is_null()));
    }
    data
}

#[async_trait]
impl SearchProvider for Ymgal {
    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>> {
        let response = self
            .api(
                context,
                "/open/archive/search-game",
                &[
                    ("mode", "list"),
                    ("keyword", query.trim()),
                    ("pageNum", "1"),
                    ("pageSize", &limit.min(20).to_string()),
                ],
            )
            .await?;
        values(&response["result"])
            .iter()
            .map(|item| {
                let mut data = base_data(item);
                member(&mut data, "developer", item.get("orgName"));
                Ok(Draft::new(Source::Ymgal, required_id(&item["id"])?, data))
            })
            .collect()
    }

    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft> {
        let id = id.trim();
        let digits = numeric_id(
            id.get(..2)
                .filter(|prefix| prefix.eq_ignore_ascii_case("ga"))
                .map_or(id, |_| &id[2..]),
        )?;
        let canonical_id = digits.trim_start_matches('0');
        let digits = if canonical_id.is_empty() {
            "0"
        } else {
            canonical_id
        };
        let reply = self
            .api(context, "/open/archive", &[("gid", digits)])
            .await?;
        let item = &reply["game"];
        let id = required_id(&item["gid"])?;
        let mut data = base_data(item);
        member(&mut data, "summary", item.get("introduction"));
        member(&mut data, "nsfw", item.get("restricted"));
        let aliases: Vec<_> = values(&item["extensionName"])
            .iter()
            .filter_map(|entry| entry["name"].as_str().filter(|name| !name.is_empty()))
            .collect();
        field(
            &mut data,
            "aliases",
            (!aliases.is_empty()).then_some(aliases),
        );
        if let Ok(org) = required_id(&item["developerId"]) {
            match self.api(context, "/open/archive", &[("orgId", &org)]).await {
                Ok(reply) => {
                    let org = &reply["org"];
                    field(
                        &mut data,
                        "developer",
                        trimmed_name(&org["chineseName"]).or_else(|| trimmed_name(&org["name"])),
                    );
                }
                Err(error) if error.status == Some(429) => return Err(error),
                Err(_) => {}
            }
        }
        Ok(Draft::new(Source::Ymgal, id, data))
    }
}

fn trimmed_name(value: &Value) -> Option<&str> {
    value.as_str().filter(|name| !name.is_empty())
}
