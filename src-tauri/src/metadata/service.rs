use super::provider::{Context, Draft, Source, SteamMatch, registry, validate_lookup_id};
use super::providers::{bgm_account, hikarinagi_account, nextmoe_account, vndb_account};
use super::transport::{Error, HttpTransport, Result};
pub(crate) use crate::database::preferences::Preferences;
use crate::entity::user::OAuthProvider;
use crate::network::metadata_client;
use crate::oauth::session::{Snapshot, ensure_generation, get_session, logout_session};
use sea_orm::DatabaseConnection;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Options {
    #[serde(skip)]
    pub(super) language: String,
    #[serde(skip)]
    pub(super) spoiler_level: u8,
    pub(super) references_only: bool,
    pub(super) token: Option<String>,
    pub(super) user_id: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum Operation {
    #[serde(skip)]
    Lookup {
        source: Source,
        external_id: String,
    },
    LookupIds {
        source: Source,
        ids: Vec<String>,
    },
    Search {
        query: String,
        limit: u32,
        steam_app_id: Option<u32>,
    },
    SteamCandidates {
        ids: Vec<String>,
    },
    SteamIds {
        ids: Vec<u32>,
    },
    Get {
        external_id: String,
    },
    Batch {
        ids: Vec<String>,
    },
    Account {
        request: AccountAction,
    },
}

#[derive(Clone, Deserialize)]
#[serde(tag = "source", rename_all = "lowercase")]
pub(crate) enum AccountAction {
    Bgm(bgm_account::Action),
    Hikarinagi(hikarinagi_account::Action),
    Kun(nextmoe_account::Action),
    Vndb(vndb_account::Action),
}

impl AccountAction {
    async fn execute(self, source: Source, ctx: &Context<'_>) -> Result<Value> {
        match (source, self) {
            (Source::Bgm, Self::Bgm(action)) => action.execute(ctx).await,
            (Source::Hikarinagi, Self::Hikarinagi(action)) => action.execute(ctx).await,
            (Source::Kun, Self::Kun(action)) => action.execute(ctx).await,
            (Source::Vndb, Self::Vndb(action)) => action.execute(ctx).await,
            _ => Err(Error::new(
                "metadata_operation_invalid",
                "账号操作与来源不一致",
            )),
        }
    }
}

pub(crate) enum Reply {
    Ids(Vec<String>),
    Candidates(Vec<Draft>),
    Detail(Draft),
    Json(Value),
}

pub(super) async fn execute(
    source: Source,
    operation: &Operation,
    options: &Options,
) -> Result<Reply> {
    if source == Source::Hikarinagi && options.token.as_deref().is_none_or(str::is_empty) {
        return Err(Error::new(
            "hikarinagi_auth_missing",
            "未配置 Hikarinagi 登录",
        ));
    }
    let (client, proxy) = metadata_client();
    let transport = HttpTransport::new(
        client,
        source,
        options.token.as_deref(),
        options.user_id.as_deref(),
        &proxy,
    );
    let context = Context {
        transport: &transport,
        token: options.token.as_deref(),
        language: &options.language,
        spoiler_level: options.spoiler_level,
        references_only: options.references_only,
    };
    let provider = registry(source);
    match operation {
        Operation::Lookup {
            source,
            external_id,
        } => {
            let mut matches = provider
                .lookup_ids(&context, *source, std::slice::from_ref(external_id))
                .await?;
            Ok(Reply::Ids(matches.remove(external_id).unwrap_or_default()))
        }
        Operation::LookupIds { source, ids } => {
            for id in ids {
                validate_lookup_id(*source, id)?;
            }
            Ok(Reply::Json(serde_json::json!(
                provider.lookup_ids(&context, *source, ids).await?
            )))
        }
        Operation::Search {
            query,
            limit,
            steam_app_id,
        } => provider
            .search_with_steam(&context, query, *limit, *steam_app_id)
            .await
            .map(Reply::Candidates),
        Operation::SteamCandidates { ids } => provider
            .steam_candidates(&context, ids, SteamMatch::Candidate)
            .await
            .map(Reply::Candidates),
        Operation::SteamIds { ids } => Ok(Reply::Json(serde_json::json!(
            provider.steam_ids(&context, ids).await?
        ))),
        Operation::Account { request } => request
            .clone()
            .execute(source, &context)
            .await
            .map(Reply::Json),
        Operation::Batch { ids } => provider
            .get_many(&context, ids)
            .await
            .map(Reply::Candidates),
        Operation::Get { external_id } => {
            provider.get(&context, external_id).await.map(Reply::Detail)
        }
    }
}

async fn lookup_session(
    db: &DatabaseConnection,
    provider: OAuthProvider,
    rejected: Option<String>,
    generation: Option<u64>,
) -> std::result::Result<Snapshot, String> {
    // 取消查询时仍须保存服务端已轮换的凭据；仅会话操作可独立完成。
    let db = db.clone();
    tokio::spawn(async move { get_session(&db, provider, rejected, generation).await })
        .await
        .map_err(|_| "OAuth 会话读取任务中断".to_owned())?
}

pub(crate) async fn with_session(
    db: &DatabaseConnection,
    source: Source,
    operation: Operation,
    preferences: &Preferences,
) -> Result<Reply> {
    let mut options = Options {
        language: preferences.language.clone(),
        spoiler_level: preferences.spoiler_level,
        ..Options::default()
    };
    let Some(provider) = source.oauth() else {
        return execute(source, &operation, &options).await;
    };
    let fallback = source == Source::Kun;
    let snapshot = match lookup_session(db, provider, None, None).await {
        Ok(snapshot) => snapshot,
        Err(message) if fallback && !message.starts_with("oauth_session_changed:") => {
            return execute(source, &operation, &options).await;
        }
        Err(message) => return Err(session_error(message)),
    };
    options.token = snapshot.access_token().map(str::to_owned);
    options.user_id = snapshot.user_id().map(str::to_owned);
    let result = execute(source, &operation, &options).await;
    let generation = snapshot.generation();
    ensure_generation(provider, generation)
        .await
        .map_err(session_error)?;

    if result
        .as_ref()
        .is_err_and(|error| error.status == Some(401))
        && options.token.is_some()
    {
        let refresh = lookup_session(db, provider, options.token.take(), Some(generation)).await;
        let refreshed = match refresh {
            Ok(snapshot) => snapshot,
            Err(message) if !fallback || message.starts_with("oauth_session_changed:") => {
                return Err(session_error(message));
            }
            Err(_) => {
                options.user_id = None;
                return execute(source, &operation, &options).await;
            }
        };
        options.token = refreshed.access_token().map(str::to_owned);
        options.user_id = refreshed.user_id().map(str::to_owned);
        if options.token.is_none() && !fallback {
            return Err(Error::new("oauth_auth_expired", "登录已失效，请重新登录"));
        }
        let retry = execute(source, &operation, &options).await;
        ensure_generation(provider, generation)
            .await
            .map_err(session_error)?;
        if retry.as_ref().is_err_and(|error| error.status == Some(401))
            && let Some(token) = options.token.take()
        {
            logout_session(db, provider, Some(generation), Some(token))
                .await
                .map_err(session_error)?;
            if !fallback {
                return Err(Error::new("oauth_auth_expired", "登录已失效，请重新登录"));
            }
            options.user_id = None;
            return execute(source, &operation, &options).await;
        }
        return with_public_fallback(source, &operation, &mut options, retry).await;
    }
    with_public_fallback(source, &operation, &mut options, result).await
}

fn session_error(message: String) -> Error {
    if message.starts_with("oauth_session_changed:") {
        Error::new("metadata_lookup_cancelled", "账号会话已更改")
    } else {
        Error::new("oauth_session_failed", message)
    }
}

async fn with_public_fallback(
    source: Source,
    operation: &Operation,
    options: &mut Options,
    result: Result<Reply>,
) -> Result<Reply> {
    if source == Source::Kun
        && options.token.is_some()
        && result
            .as_ref()
            .is_err_and(|error| error.status == Some(403))
    {
        options.token = None;
        options.user_id = None;
        return execute(source, operation, options).await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn external_lookups_require_one_canonical_id_per_key() {
        assert!(validate_lookup_id(Source::Bgm, "3154").is_ok());
        assert!(validate_lookup_id(Source::Vndb, "v2002").is_ok());
        for id in ["v", "v1,v2", "v01", "v0", "1", "v18446744073709551616"] {
            assert!(validate_lookup_id(Source::Vndb, id).is_err());
        }
        assert!(validate_lookup_id(Source::Bgm, "1,bangumi:2").is_err());
        assert!(validate_lookup_id(Source::Kun, "12").is_err());
    }

    #[test]
    fn accepts_account_operations_at_the_ipc_boundary() {
        let operation: Operation = serde_json::from_value(json!({
            "action": "account",
            "request": {"source": "kun", "operation": "update_rating", "id": "40",
                "overall": 7, "short_summary": "例", "spoiler_level": "portion"}
        }))
        .unwrap();
        assert!(matches!(
            operation,
            Operation::Account {
                request: AccountAction::Kun(nextmoe_account::Action::UpdateRating { .. })
            }
        ));
    }
}
