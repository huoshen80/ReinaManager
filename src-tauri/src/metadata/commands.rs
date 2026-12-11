use std::collections::HashMap;
use std::time::{Duration, Instant};

use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, State};
use tauri_plugin_store::StoreExt;
use tokio::sync::oneshot;

use super::provider::{Context, Draft, Source, registry};
use super::providers::{bgm_account, hikarinagi_account, nextmoe_account, vndb_account};
use super::transport::{Error, HttpTransport, Result};
use crate::oauth::session::{ensure_generation, get_session, logout_session};
use crate::utils::http::{ProxyConfig, metadata_client, update_proxy_config};

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Options {
    language: String,
    spoiler_level: u8,
    references_only: bool,
    token: Option<String>,
    user_id: Option<String>,
    proxy_url: Option<String>,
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

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Preferences {
    pub mixed_sources: Vec<Source>,
    pub language: String,
    pub spoiler_level: u8,
    pub proxy_url: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            mixed_sources: vec![Source::Vndb, Source::Hikarinagi],
            language: "zh-CN".into(),
            spoiler_level: 0,
            proxy_url: String::new(),
        }
    }
}

const KEY: &str = "metadata_preferences";
const SETTINGS: &str = "settings.json";

pub(crate) fn read_preferences(app: &AppHandle) -> Result<Preferences> {
    let value = app.store(SETTINGS).map_err(preferences_error)?.get(KEY);
    value
        .map(serde_json::from_value)
        .transpose()
        .map(|preferences| preferences.unwrap_or_default())
        .map_err(preferences_error)
}

fn preferences_error(error: impl std::fmt::Display) -> Error {
    Error::new(
        "metadata_preferences_failed",
        format!("元数据设置读取或保存失败: {error}"),
    )
}

#[tauri::command]
pub(crate) fn metadata_save_preferences(app: AppHandle, preferences: Preferences) -> Result<()> {
    let store = app.store(SETTINGS).map_err(preferences_error)?;
    store.set(
        KEY,
        serde_json::to_value(preferences).map_err(preferences_error)?,
    );
    store.save().map_err(preferences_error)
}

pub(crate) fn initialize_proxy(app: &AppHandle) {
    let result = read_preferences(app).and_then(|preferences| {
        if preferences.proxy_url.is_empty() {
            return Ok(());
        }
        update_proxy_config(ProxyConfig {
            url: preferences.proxy_url,
        })
        .map_err(|_| Error::new("metadata_proxy_invalid", "元数据代理配置无效"))
    });
    if let Err(error) = result {
        log::warn!("{}", error.message);
    }
}

pub(crate) enum Reply {
    Candidates(Vec<Draft>),
    Detail(Draft),
    Account(Value),
}

fn with_tag_origins(draft: Draft) -> Result<Value> {
    let mut metadata =
        serde_json::to_value(&draft).map_err(|error| Error::parse(error.to_string()))?;
    if !draft.tag_origins.is_empty() {
        metadata["tag_origins"] = json!(draft.tag_origins);
    }
    Ok(metadata)
}

async fn execute(source: Source, operation: &Operation, options: &Options) -> Result<Reply> {
    if source == Source::Hikarinagi && options.token.as_deref().is_none_or(str::is_empty) {
        return Err(Error::new(
            "hikarinagi_auth_missing",
            "未配置 Hikarinagi 登录",
        ));
    }
    let (client, proxy) = metadata_client(options.proxy_url.as_deref())
        .map_err(|_| Error::new("metadata_proxy_invalid", "元数据代理配置无效"))?;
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

#[derive(Default)]
pub(crate) struct Lookups(parking_lot::Mutex<HashMap<String, Pending>>);

enum Pending {
    Running(oneshot::Sender<()>),
    Cancelled(Instant),
}

impl Lookups {
    fn start(&self, key: &str) -> Result<oneshot::Receiver<()>> {
        use std::collections::hash_map::Entry;
        let mut pending = self.0.lock();
        pending.retain(|_, state| match state {
            Pending::Running(_) => true,
            Pending::Cancelled(at) => at.elapsed() < Duration::from_secs(10),
        });
        match pending.entry(key.to_owned()) {
            Entry::Vacant(entry) => {
                let (sender, receiver) = oneshot::channel();
                entry.insert(Pending::Running(sender));
                Ok(receiver)
            }
            Entry::Occupied(entry) => match entry.get() {
                Pending::Cancelled(_) => {
                    entry.remove();
                    Err(cancelled())
                }
                Pending::Running(_) => Err(Error::new(
                    "metadata_lookup_duplicate",
                    "元数据请求 ID 重复",
                )),
            },
        }
    }
}

fn cancelled() -> Error {
    Error::new("metadata_lookup_cancelled", "元数据请求已取消")
}

#[tauri::command]
pub(crate) fn metadata_cancel_lookup(lookups: State<'_, Lookups>, lookup_id: String) {
    let mut pending = lookups.0.lock();
    match pending.remove(&lookup_id) {
        Some(Pending::Running(sender)) => {
            let _ = sender.send(());
        }
        _ => {
            // IPC 两条消息可由不同任务处理，允许取消先于查询抵达。
            pending.insert(lookup_id, Pending::Cancelled(Instant::now()));
        }
    }
}

#[tauri::command]
pub(crate) async fn metadata_lookup(
    lookups: State<'_, Lookups>,
    source: Source,
    operation: Operation,
    options: Options,
    lookup_id: String,
) -> Result<Value> {
    let cancel = lookups.start(&lookup_id)?;
    let result = tokio::select! {
        biased;
        _ = cancel => Err(cancelled()),
        result = execute(source, &operation, &options) => result,
    };
    lookups.0.lock().remove(&lookup_id);
    match result? {
        Reply::Candidates(drafts) => {
            let values = drafts
                .into_iter()
                .map(with_tag_origins)
                .collect::<Result<Vec<_>>>()?;
            Ok(Value::Array(values))
        }
        Reply::Detail(draft) => with_tag_origins(draft),
        Reply::Account(value) => Ok(value),
    }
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
    let snapshot = match get_session(db, provider, None, None).await {
        Ok(snapshot) => snapshot,
        Err(message) if fallback && !message.starts_with("oauth_session_changed:") => {
            return execute(source, &operation, &options).await;
        }
        Err(message) => return Err(Error::new("oauth_session_failed", message)),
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
        let refresh = get_session(db, provider, options.token.take(), Some(generation)).await;
        let refreshed = match refresh {
            Ok(snapshot) => snapshot,
            Err(message) if !fallback || message.starts_with("oauth_session_changed:") => {
                return Err(session_error(message));
            }
            Err(_) => return execute(source, &operation, &options).await,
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
            return execute(source, &operation, &options).await;
        }
        return with_public_fallback(source, &operation, &mut options, retry).await;
    }
    with_public_fallback(source, &operation, &mut options, result).await
}

fn session_error(message: String) -> Error {
    Error::new("oauth_session_failed", message)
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
