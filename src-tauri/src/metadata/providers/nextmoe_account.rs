use serde::Deserialize;
use serde_json::{Value, json};

use crate::metadata::provider::{Context, member, numeric_id, trimmed, values};
use crate::metadata::transport::{Error, Request, Result};

const BASE: &str = "https://api.nextmoe.dev/v2/me";

#[derive(Clone, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub(crate) enum Action {
    Profile,
    WorksPage {
        cursor: Option<String>,
    },
    WorkStates {
        ids: Vec<String>,
    },
    WorkState {
        id: String,
    },
    UpdateWorkState {
        id: String,
        state: String,
    },
    UpdatePlaytime {
        id: String,
        minutes: f64,
    },
    UpdateRating {
        id: String,
        overall: f64,
        short_summary: String,
        spoiler_level: String,
    },
}

impl Action {
    pub(crate) async fn execute(self, ctx: &Context<'_>) -> Result<Value> {
        match self {
            Self::Profile => profile(ctx).await,
            Self::WorksPage { cursor } => {
                let mut request = Request::get(format!("{BASE}/works"))?
                    .params(&[("limit", "100"), ("nsfw", "true")]);
                if let Some(cursor) = &cursor {
                    request = request.params(&[("cursor", cursor)]);
                }
                ctx.json(request.bearer(ctx.token)).await
            }
            Self::WorkStates { ids } => {
                for id in &ids {
                    validate_id(id)?;
                }
                let mut states = Vec::new();
                for batch in ids.chunks(100) {
                    let page = ctx
                        .json(
                            Request::get(format!("{BASE}/work-states"))?
                                .params(&[("work_ids", &batch.join(",")), ("nsfw", "true")])
                                .bearer(ctx.token),
                        )
                        .await?;
                    states.extend_from_slice(values(&page["items"]));
                }
                Ok(Value::Array(states))
            }
            Self::WorkState { id } => get_optional(ctx, &state_url(&id)?).await,
            Self::UpdateWorkState { id, state } => update_state(ctx, &id, &state).await,
            Self::UpdatePlaytime { id, minutes } => {
                let url = format!("{BASE}/playtimes/{}", validate_id(&id)?);
                if minutes.fract() != 0.0 || !(0.0..=60000.0).contains(&minutes) {
                    return Err(Error::new(
                        "nextmoe_playtime_invalid",
                        "Kungal 游玩时长须为 0–60000 分钟（最多 1000 小时）。",
                    ));
                }
                update(ctx, &url, json!({"minutes": minutes as u32})).await
            }
            Self::UpdateRating {
                id,
                overall,
                short_summary,
                spoiler_level,
            } => update_rating(ctx, &id, overall, &short_summary, &spoiler_level).await,
        }
    }
}

fn validate_id(id: &str) -> Result<&str> {
    let numeric = numeric_id(id)?;
    if numeric != id {
        return Err(Error::invalid_id());
    }
    Ok(numeric)
}

fn state_url(id: &str) -> Result<String> {
    Ok(format!("{BASE}/work-states/{}", validate_id(id)?))
}

async fn profile(ctx: &Context<'_>) -> Result<Value> {
    let profile = ctx
        .json(
            Request::get("https://account.nextmoe.com/api/v1/oauth/userinfo")?
                .unmetered()
                .bearer(ctx.token),
        )
        .await?;
    if trimmed(&profile["sub"]).is_none()
        || ["name", "picture"]
            .iter()
            .any(|key| !profile[key].is_null() && !profile[key].is_string())
    {
        return Err(Error::parse("Kungal 用户资料响应无效"));
    }
    Ok(profile)
}

async fn get_optional(ctx: &Context<'_>, url: &str) -> Result<Value> {
    match ctx.json(Request::get(url)?.bearer(ctx.token)).await {
        Err(error) if error.status == Some(404) => Ok(Value::Null),
        result => result,
    }
}

async fn update(ctx: &Context<'_>, url: &str, data: Value) -> Result<Value> {
    ctx.json(Request::put(url, data)?.bearer(ctx.token)).await?;
    Ok(json!(true))
}

async fn update_state(ctx: &Context<'_>, id: &str, state: &str) -> Result<Value> {
    let url = state_url(id)?;
    let mut data = json!({ "state": state });
    // PUT 会清空省略的进度。回到想玩时，服务端要求清除进度。
    if state != "wish" {
        let previous = get_optional(ctx, &url).await?;
        if let Some(completion) = previous
            .get("completion")
            .filter(|value| !value.is_null() && **value != 0)
        {
            data["completion"] = completion.clone();
        }
    }
    update(ctx, &url, data).await
}

async fn update_rating(
    ctx: &Context<'_>,
    id: &str,
    overall: f64,
    short_summary: &str,
    spoiler_level: &str,
) -> Result<Value> {
    let url = format!("{BASE}/ratings/{}", validate_id(id)?);
    if overall.fract() != 0.0 || !(1.0..=10.0).contains(&overall) {
        return Err(Error::new(
            "nextmoe_rating_required",
            "Kungal 暂不支持单独清空评分，请填写 1–10 分或取消勾选 Kungal。",
        ));
    }
    if short_summary.chars().count() > 2000 {
        return Err(Error::new(
            "nextmoe_review_too_long",
            "Kungal 短评不能超过 2000 字，请缩短后重试。",
        ));
    }
    // 评价是整体替换，保留用户在来源站点设置的推荐和分项评分。
    let previous = get_optional(ctx, &url).await?;
    let mut data = serde_json::Map::new();
    data.insert("overall".into(), json!(overall as u32));
    data.insert("short_summary".into(), json!(short_summary));
    data.insert("spoiler_level".into(), json!(spoiler_level));
    data.insert(
        "recommend".into(),
        previous["recommend"]
            .as_str()
            .map_or_else(|| json!("neutral"), |value| json!(value)),
    );
    member(
        &mut data,
        "aspect_scores",
        previous
            .get("aspect_scores")
            .filter(|value| !value.is_null()),
    );
    update(ctx, &url, Value::Object(data)).await
}
