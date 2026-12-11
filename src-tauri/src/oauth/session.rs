use crate::database::repository::settings_repository::SettingsRepository;
use crate::entity::user::OAuthProvider;
use chrono::Utc;
use sea_orm::{DatabaseConnection, DbErr};
use serde::Serialize;
use serde_json::Value;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::Mutex;

pub const CHANGED: &str = "oauth_session_changed: OAuth session changed";
pub const STORE_ERROR: &str = "oauth_store_failed: 保存或读取 OAuth 会话失败";

impl OAuthProvider {
    fn attempt(self) -> &'static AtomicU64 {
        static ATTEMPTS: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
        &ATTEMPTS[self as usize]
    }
    fn state(self) -> &'static Mutex<Session> {
        static SESSIONS: OnceLock<[Mutex<Session>; 3]> = OnceLock::new();
        &SESSIONS.get_or_init(|| std::array::from_fn(|_| Mutex::new(Session::default())))
            [self as usize]
    }
}

#[derive(Default)]
struct Session {
    generation: u64,
    revision: u64,
    refresh: Arc<Mutex<()>>,
    pending: Option<(String, Value)>,
    expired: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    generation: u64,
    revision: u64,
    auth: Option<Value>,
    expired: bool,
}

impl Snapshot {
    pub(crate) fn access_token(&self) -> Option<&str> {
        self.auth.as_ref()?.get("access_token")?.as_str()
    }

    pub(crate) fn user_id(&self) -> Option<&str> {
        self.auth.as_ref()?.get("user_id")?.as_str()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }
}

impl Session {
    fn snapshot(&self, auth: Option<Value>) -> Snapshot {
        Snapshot {
            generation: self.generation,
            revision: self.revision,
            auth,
            expired: self.expired,
        }
    }
    fn expire(&mut self) {
        self.revision += 1;
        self.refresh = Arc::default();
        self.pending = None;
        self.expired = true;
    }
    fn replace(&mut self, expired: bool) {
        self.generation += 1;
        self.revision += 1;
        self.refresh = Arc::default();
        self.pending = None;
        self.expired = expired;
    }
}

pub fn begin_login(provider: OAuthProvider) {
    provider.attempt().fetch_add(1, Ordering::SeqCst);
}

pub async fn login_ticket(provider: OAuthProvider) -> (u64, u64) {
    let state = provider.state().lock().await;
    (state.generation, provider.attempt().load(Ordering::SeqCst))
}

pub async fn replace_auth(
    db: &DatabaseConnection,
    provider: OAuthProvider,
    ticket: Option<(u64, u64)>,
    auth: Option<Value>,
) -> Result<Snapshot, String> {
    replace(db, provider, provider.state(), ticket, auth).await
}

async fn replace(
    db: &DatabaseConnection,
    provider: OAuthProvider,
    sessions: &Mutex<Session>,
    ticket: Option<(u64, u64)>,
    auth: Option<Value>,
) -> Result<Snapshot, String> {
    let mut state = sessions.lock().await;

    if ticket.is_some_and(|ticket| {
        ticket != (state.generation, provider.attempt().load(Ordering::SeqCst))
    }) {
        return Err(CHANGED.into());
    }
    let previous = if ticket.is_some() {
        SettingsRepository::get_oauth_credentials(db, provider)
            .await
            .map_err(storage_error)?
    } else {
        None
    };
    SettingsRepository::save_oauth_credentials(db, provider, auth.as_ref())
        .await
        .map_err(storage_error)?;
    if ticket.is_some_and(|ticket| ticket.1 != provider.attempt().load(Ordering::SeqCst)) {
        SettingsRepository::save_oauth_credentials(db, provider, previous.as_ref())
            .await
            .map_err(storage_error)?;
        return Err(CHANGED.into());
    }
    state.replace(false);
    Ok(state.snapshot(auth))
}

fn storage_error(error: DbErr) -> String {
    format!("{STORE_ERROR}: {error}")
}

async fn flush_refresh(
    db: &DatabaseConnection,
    provider: OAuthProvider,
    state: &mut Session,
) -> Result<(), String> {
    if let Some((expected, patch)) = &state.pending {
        let saved = SettingsRepository::update_oauth_credentials(db, provider, expected, patch)
            .await
            .map_err(storage_error)?;
        state.pending = None;
        if !saved {
            return Err(CHANGED.into());
        }
        state.revision += 1;
    }
    Ok(())
}

pub async fn update_profile(
    db: &DatabaseConnection,
    provider: OAuthProvider,
    access_token: &str,
    patch: Value,
) -> Result<Option<Snapshot>, String> {
    let mut state = provider.state().lock().await;
    flush_refresh(db, provider, &mut state).await?;
    let auth = SettingsRepository::update_oauth_profile(db, provider, access_token, &patch)
        .await
        .map_err(storage_error)?;
    if let Some(auth) = auth {
        state.revision += 1;
        Ok(Some(state.snapshot(Some(auth))))
    } else {
        Ok(None)
    }
}

async fn get_auth<F, Fut>(
    db: &DatabaseConnection,
    provider: OAuthProvider,
    sessions: &Mutex<Session>,
    rejected: Option<&str>,
    expected_generation: Option<u64>,
    request: F,
) -> Result<Snapshot, String>
where
    F: FnOnce(Value) -> Fut,
    Fut: std::future::Future<Output = Result<Value, String>>,
{
    let gate = sessions.lock().await.refresh.clone();
    let _refresh = gate.lock().await;
    let mut state = sessions.lock().await;
    if expected_generation.is_some_and(|generation| generation != state.generation)
        || !Arc::ptr_eq(&state.refresh, &gate)
    {
        return Err(CHANGED.into());
    }
    flush_refresh(db, provider, &mut state).await?;
    let Some(auth) = SettingsRepository::get_oauth_credentials(db, provider)
        .await
        .map_err(storage_error)?
    else {
        return Ok(state.snapshot(None));
    };
    let access = auth["access_token"].as_str().unwrap_or_default();
    let expires = auth["expires_at"].as_i64();
    if access.is_empty() {
        return Ok(state.snapshot(None));
    }
    let rejected_current = rejected == Some(access);
    if !rejected_current && expires.is_none_or(|expires| expires > Utc::now().timestamp() + 60) {
        return Ok(state.snapshot(Some(auth)));
    }
    let refresh = auth["refresh_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .map(str::to_owned);
    let Some(refresh) = refresh else {
        SettingsRepository::save_oauth_credentials(db, provider, None)
            .await
            .map_err(storage_error)?;
        state.expire();
        return Ok(state.snapshot(None));
    };
    drop(state);
    let response = request(auth).await;
    let mut state = sessions.lock().await;
    if !Arc::ptr_eq(&state.refresh, &gate) {
        return Err(CHANGED.into());
    }
    match response {
        Ok(patch) => {
            state.pending = Some((refresh, patch));
            flush_refresh(db, provider, &mut state).await?;
        }
        Err(error) if error.starts_with("oauth_auth_expired:") => {
            SettingsRepository::save_oauth_credentials(db, provider, None)
                .await
                .map_err(storage_error)?;
            state.replace(true);
        }
        Err(error) => return Err(error),
    }
    Ok(state.snapshot(
        SettingsRepository::get_oauth_credentials(db, provider)
            .await
            .map_err(storage_error)?,
    ))
}

pub(crate) async fn ensure_generation(source: OAuthProvider, expected: u64) -> Result<(), String> {
    if source.state().lock().await.generation != expected {
        return Err(CHANGED.into());
    }
    Ok(())
}

pub(crate) async fn get_session(
    db: &DatabaseConnection,
    source: OAuthProvider,
    rejected_access_token: Option<String>,
    expected_generation: Option<u64>,
) -> Result<Snapshot, String> {
    let snapshot = get_auth(
        db,
        source,
        source.state(),
        rejected_access_token.as_deref(),
        expected_generation,
        |auth| async move {
            match source {
                OAuthProvider::Bgm => super::bgm_auth::refresh_credentials(&auth).await,
                OAuthProvider::Hikarinagi => {
                    super::hikarinagi_auth::refresh_credentials(&auth).await
                }
                OAuthProvider::Nextmoe => super::nextmoe_auth::refresh_credentials(&auth).await,
            }
        },
    )
    .await?;
    if let (OAuthProvider::Nextmoe, Some(auth)) = (source, &snapshot.auth) {
        super::nextmoe_auth::validate_scope(auth)?;
    }
    Ok(snapshot)
}

pub(crate) async fn logout_session(
    db: &DatabaseConnection,
    source: OAuthProvider,
    generation: Option<u64>,
    access_token: Option<String>,
) -> Result<Snapshot, String> {
    if generation.is_none() {
        begin_login(source);
        super::shared::cancel_oauth_callback(
            23380,
            match source {
                OAuthProvider::Bgm => "/callback",
                OAuthProvider::Hikarinagi => "/callback/hikarinagi",
                OAuthProvider::Nextmoe => "/callback/nextmoe",
            },
        )?;
    }
    logout(
        db,
        source,
        source.state(),
        generation,
        access_token.as_deref(),
    )
    .await
}

async fn logout(
    db: &DatabaseConnection,
    source: OAuthProvider,
    sessions: &Mutex<Session>,
    generation: Option<u64>,
    access: Option<&str>,
) -> Result<Snapshot, String> {
    let mut state = sessions.lock().await;
    if generation.is_some_and(|expected| expected != state.generation) {
        return Err(CHANGED.into());
    }
    if let Some(expected) = access {
        let auth = SettingsRepository::get_oauth_credentials(db, source)
            .await
            .map_err(storage_error)?;
        if auth.as_ref().and_then(|auth| auth["access_token"].as_str()) != Some(expected) {
            return Err(CHANGED.into());
        }
    }
    SettingsRepository::save_oauth_credentials(db, source, None)
        .await
        .map_err(storage_error)?;
    if access.is_some() {
        state.expire();
    } else {
        state.replace(false);
    }
    Ok(state.snapshot(None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{ConnectionTrait, Database};
    use serde_json::json;
    use std::time::Duration;

    const SCHEMA: &str = "CREATE TABLE user(id INTEGER PRIMARY KEY, bgm_auth TEXT, hikarinagi_auth TEXT, nextmoe_auth TEXT, default_le_launch INTEGER NOT NULL DEFAULT 0, default_magpie INTEGER NOT NULL DEFAULT 0)";
    const PROVIDERS: [OAuthProvider; 3] = [
        OAuthProvider::Bgm,
        OAuthProvider::Hikarinagi,
        OAuthProvider::Nextmoe,
    ];

    #[tokio::test]
    async fn logout_and_switch_cancel_old_successes_errors_and_waiters() {
        for source in PROVIDERS {
            for expired in [false, true] {
                let db = Database::connect("sqlite::memory:").await.unwrap();
                db.execute_unprepared(SCHEMA).await.unwrap();
                let sessions = Arc::new(Mutex::new(Session::default()));
                replace(
                    &db,
                    source,
                    &sessions,
                    None,
                    Some(
                        json!({"access_token":"old","refresh_token":"old-refresh","expires_at":0}),
                    ),
                )
                .await
                .unwrap();
                let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
                let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
                let task_db = db.clone();
                let task_sessions = sessions.clone();
                let old = tokio::spawn(async move {
                    get_auth(
                        &task_db,
                        source,
                        &task_sessions,
                        None,
                        None,
                        |_| async move {
                            entered_tx.send(()).unwrap();
                            reply_rx.await.unwrap()
                        },
                    )
                    .await
                });
                entered_rx.await.unwrap();
                let waiter = get_auth(&db, source, &sessions, Some("old"), Some(1), |_| async {
                    Err("旧等待者不能刷新新账号".into())
                });
                tokio::pin!(waiter);
                assert!(
                    tokio::time::timeout(Duration::from_millis(10), &mut waiter)
                        .await
                        .is_err()
                );
                let exited = tokio::time::timeout(
                    Duration::from_secs(1),
                    logout(&db, source, &sessions, None, None),
                )
                .await;
                if exited.is_err() {
                    old.abort();
                    panic!("退出不能等待网络");
                }
                assert!(exited.unwrap().unwrap().auth.is_none());
                replace(&db,source,&sessions,None,Some(json!({"access_token":"other","refresh_token":"other-refresh","expires_at":0,"name":"other-account"}))).await.unwrap();
                let current=tokio::time::timeout(Duration::from_secs(1),get_auth(&db,source,&sessions,None,None,|_|async{
                    Ok(json!({"access_token":"other-fresh","refresh_token":"other-fresh-refresh","expires_at":Utc::now().timestamp()+3600}))
                })).await.unwrap().unwrap();
                reply_tx
                    .send(if expired {
                        Err("oauth_auth_expired: rejected".into())
                    } else {
                        Ok(json!({"access_token":"stale","refresh_token":"stale-refresh"}))
                    })
                    .ok()
                    .unwrap();
                assert_eq!(old.await.unwrap().unwrap_err(), CHANGED);
                assert_eq!(waiter.await.unwrap_err(), CHANGED);
                assert!(
                    SettingsRepository::update_oauth_profile(
                        &db,
                        source,
                        "old",
                        &json!({"name":"stale-profile"})
                    )
                    .await
                    .unwrap()
                    .is_none()
                );
                let stored = SettingsRepository::get_oauth_credentials(&db, source)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(stored["access_token"], "other-fresh");
                assert_eq!(stored["name"], "other-account");
                assert_eq!(current.auth, Some(stored));
                assert!(
                    replace(
                        &db,
                        source,
                        &sessions,
                        Some((1, source.attempt().load(Ordering::SeqCst))),
                        Some(serde_json::json!({"access_token":"late-login"}))
                    )
                    .await
                    .is_err()
                );
                assert!(
                    logout(&db, source, &sessions, Some(1), Some("old"))
                        .await
                        .is_err()
                );
            }
        }
    }

    #[tokio::test]
    async fn one_refresh_serves_concurrent_rejections_and_preserves_profile() {
        for source in PROVIDERS {
            let db = Database::connect("sqlite::memory:").await.unwrap();
            db.execute_unprepared(SCHEMA).await.unwrap();
            let sessions = Arc::new(Mutex::new(Session::default()));
            replace(&db,source,&sessions,None,Some(json!({"access_token":"old","refresh_token":"refresh","expires_at":0,"name":"before"}))).await.unwrap();
            let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
            let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
            let task_db = db.clone();
            let task_sessions = sessions.clone();
            let first = tokio::spawn(async move {
                get_auth(
                    &task_db,
                    source,
                    &task_sessions,
                    Some("old"),
                    Some(1),
                    |_| async move {
                        entered_tx.send(()).unwrap();
                        reply_rx.await.unwrap()
                    },
                )
                .await
            });
            entered_rx.await.unwrap();
            let second = get_auth(&db, source, &sessions, Some("old"), Some(1), |_| async {
                Err("同一凭据不能重复刷新".into())
            });
            tokio::pin!(second);
            assert!(
                tokio::time::timeout(Duration::from_millis(10), &mut second)
                    .await
                    .is_err()
            );
            let profile = SettingsRepository::update_oauth_profile(
                &db,
                source,
                "old",
                &json!({"name":"profile-fetched-during-refresh"}),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(profile["access_token"], "old");
            assert_eq!(profile["refresh_token"], "refresh");
            reply_tx.send(Ok(json!({"access_token":"fresh","refresh_token":"fresh-refresh","expires_at":Utc::now().timestamp()+3600}))).ok().unwrap();
            let first = first.await.unwrap().unwrap();
            let second = second.await.unwrap();
            assert_eq!(first.revision, second.revision);
            assert_eq!(first.auth, second.auth);
            assert_eq!(
                second.auth.unwrap()["name"],
                "profile-fetched-during-refresh"
            );
        }
    }

    #[tokio::test]
    async fn transient_errors_keep_login_and_rotated_credentials_only_retry_storage() {
        for source in PROVIDERS {
            let db = Database::connect("sqlite::memory:").await.unwrap();
            db.execute_unprepared(SCHEMA).await.unwrap();
            let sessions = Mutex::new(Session::default());
            replace(&db,source,&sessions,None,Some(json!({"access_token":"old","refresh_token":"refresh","expires_at":0,"name":"keep-profile"}))).await.unwrap();
            let error = get_auth(&db, source, &sessions, None, None, |_| async {
                Err("HTTP 500: invalid_grant".into())
            })
            .await
            .unwrap_err();
            assert!(error.contains("500"));
            assert_eq!(
                SettingsRepository::get_oauth_credentials(&db, source)
                    .await
                    .unwrap()
                    .unwrap()["access_token"],
                "old"
            );
            db.execute_unprepared("CREATE TRIGGER reject_refresh BEFORE UPDATE ON user WHEN json_extract(NEW.bgm_auth, '$.access_token') = 'fresh' OR json_extract(NEW.hikarinagi_auth, '$.access_token') = 'fresh' OR json_extract(NEW.nextmoe_auth, '$.access_token') = 'fresh' BEGIN SELECT RAISE(ABORT, 'save failed'); END").await.unwrap();
            let error = get_auth(&db,source,&sessions,None,None,|_|async{
                Ok(json!({"access_token":"fresh","refresh_token":"rotated","expires_at":Utc::now().timestamp()+3600}))
            }).await.unwrap_err();
            assert!(error.starts_with(STORE_ERROR) && error.contains("save failed"));
            db.execute_unprepared("DROP TRIGGER reject_refresh")
                .await
                .unwrap();
            let saved = get_auth(&db, source, &sessions, None, None, |_| async {
                Err("不能重发已轮换的旧凭据".into())
            })
            .await
            .unwrap()
            .auth
            .unwrap();
            assert_eq!(saved["refresh_token"], "rotated");
            assert_eq!(saved["name"], "keep-profile");
        }
    }
}
