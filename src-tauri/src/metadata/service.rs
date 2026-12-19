use super::provider::{Context, Draft, Source, registry};
use super::providers::{bgm_account, hikarinagi_account, nextmoe_account, vndb_account};
use super::transport::{Error, HttpTransport, Result};
pub(crate) use crate::database::preferences::Preferences;
use crate::entity::user::OAuthProvider;
use crate::oauth::session::{Snapshot, ensure_generation, get_session, logout_session};
use crate::utils::http::metadata_client;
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
    Search { query: String, limit: u32 },
    Get { external_id: String },
    Batch { ids: Vec<String> },
    Account { request: AccountAction },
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
    Candidates(Vec<Draft>),
    Detail(Draft),
    Account(Value),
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
        Operation::Search { query, limit } => provider
            .search(&context, query, *limit)
            .await
            .map(Reply::Candidates),
        Operation::Account { request } => request
            .clone()
            .execute(source, &context)
            .await
            .map(Reply::Account),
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
    let options = Options {
        language: preferences.language.clone(),
        spoiler_level: preferences.spoiler_level,
        ..Options::default()
    };
    let Some(provider) = source.oauth() else {
        return execute(source, &operation, &options).await;
    };
    let snapshot = match lookup_session(db, provider, None, None).await {
        Ok(snapshot) => snapshot,
        Err(message) if source == Source::Kun && !message.starts_with("oauth_session_changed:") => {
            return execute(source, &operation, &options).await;
        }
        Err(message) => return Err(session_error(message)),
    };
    with_snapshot(
        db,
        provider,
        snapshot,
        options,
        async move |options: &Options| execute(source, &operation, options).await,
    )
    .await
}

async fn with_snapshot(
    db: &DatabaseConnection,
    provider: OAuthProvider,
    snapshot: Snapshot,
    mut options: Options,
    request: impl AsyncFn(&Options) -> Result<Reply>,
) -> Result<Reply> {
    let generation = snapshot.generation();
    let check_session = async || {
        ensure_generation(provider, generation)
            .await
            .map_err(session_error)
    };
    check_session().await?;
    options.token = snapshot.access_token().map(str::to_owned);
    options.user_id = snapshot.user_id().map(str::to_owned);
    let fallback = matches!(provider, OAuthProvider::Nextmoe);

    // 与前端 inSession 一致，匿名回退仍属于最初取得快照的账号。
    let result = async {
        let mut result = request(&options).await;
        if options.token.is_some() && result.as_ref().is_err_and(|e| e.status == Some(401)) {
            check_session().await?;
            let refresh =
                lookup_session(db, provider, options.token.take(), Some(generation)).await;
            let refreshed = match refresh {
                Ok(snapshot) => snapshot,
                Err(message) if !fallback || message.starts_with("oauth_session_changed:") => {
                    return Err(session_error(message));
                }
                Err(_) => {
                    options.user_id = None;
                    return request(&options).await;
                }
            };
            options.token = refreshed.access_token().map(str::to_owned);
            options.user_id = refreshed.user_id().map(str::to_owned);
            if options.token.is_none() && !fallback {
                return Err(Error::new("oauth_auth_expired", "登录已失效，请重新登录"));
            }
            result = request(&options).await;
            if result.as_ref().is_err_and(|e| e.status == Some(401))
                && let Some(token) = options.token.take()
            {
                logout_session(db, provider, Some(generation), Some(token))
                    .await
                    .map_err(session_error)?;
                if !fallback {
                    return Err(Error::new("oauth_auth_expired", "登录已失效，请重新登录"));
                }
                options.user_id = None;
                return request(&options).await;
            }
        }
        if fallback
            && options.token.is_some()
            && result.as_ref().is_err_and(|e| e.status == Some(403))
        {
            check_session().await?;
            options.token = None;
            options.user_id = None;
            return request(&options).await;
        }
        result
    }
    .await;
    // 先检查归属再传播结果，避免旧请求的成功或错误覆盖新会话。
    check_session().await?;
    result
}

fn session_error(message: String) -> Error {
    if message.starts_with("oauth_session_changed:") {
        Error::new("metadata_lookup_cancelled", "账号会话已更改")
    } else {
        Error::new("oauth_session_failed", message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn anonymous_retry_stays_bound_to_the_original_session() {
        use crate::database::repository::games_repository::tests::setup_database;
        use crate::oauth::session::replace_auth;

        let db = setup_database().await;
        let provider = OAuthProvider::Nextmoe;
        for changed in [false, true] {
            for failed in [false, true] {
                let auth = json!({"access_token":"original","user_id":"42"});
                let snapshot = replace_auth(&db, provider, None, Some(auth)).await.unwrap();
                let attempts = std::cell::Cell::new(0);
                let result = with_snapshot(
                    &db,
                    provider,
                    snapshot,
                    Options::default(),
                    async |options| {
                        attempts.set(attempts.get() + 1);
                        if attempts.get() == 1 {
                            assert_eq!(options.token.as_deref(), Some("original"));
                            let mut error = Error::new("forbidden", "拒绝访问");
                            error.status = Some(403);
                            return Err(error);
                        }
                        assert!(options.token.is_none() && options.user_id.is_none());
                        if changed {
                            replace_auth(&db, provider, None, None).await.unwrap();
                        }
                        if failed {
                            Err(Error::not_found())
                        } else {
                            Ok(Reply::Candidates(Vec::new()))
                        }
                    },
                )
                .await;
                assert_eq!(attempts.get(), 2);
                match (changed, failed, result) {
                    (true, _, Err(error)) => assert_eq!(error.code, "metadata_lookup_cancelled"),
                    (false, true, Err(error)) => assert_eq!(error.code, "metadata_not_found"),
                    (false, false, Ok(Reply::Candidates(_))) => {}
                    _ => panic!("匿名回退未按会话归属返回结果"),
                }
            }
        }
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
