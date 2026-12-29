use super::provider::Source;
use super::resolve::{self, ResolveRequest, with_tag_origins};
use super::service::{Operation, Options, Preferences, Reply, execute};
use super::transport::{Error, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::State;
use tokio::sync::oneshot;

#[derive(Default)]
pub(crate) struct Lookups(parking_lot::Mutex<HashMap<String, Pending>>);

enum Pending {
    Running(oneshot::Sender<()>),
    Cancelled(Instant),
}

impl Lookups {
    async fn run<T>(&self, key: &str, task: impl Future<Output = Result<T>>) -> Result<T> {
        let cancel = self.start(key)?;
        let result = tokio::select! {
            biased;
            _ = cancel => Err(cancelled()),
            result = task => result,
        };
        self.0.lock().remove(key);
        result
    }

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
    lookups.cancel(lookup_id);
}

impl Lookups {
    fn cancel(&self, lookup_id: String) {
        let mut pending = self.0.lock();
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
}
#[tauri::command]
pub(crate) async fn metadata_resolve(
    lookups: State<'_, Lookups>,
    db: State<'_, sea_orm::DatabaseConnection>,
    lookup_id: String,
    request: ResolveRequest,
) -> Result<Value> {
    lookups
        .run(
            &lookup_id,
            resolve::resolve(&db, &Preferences::read(), request),
        )
        .await
}

#[tauri::command]
pub(crate) async fn metadata_lookup(
    lookups: State<'_, Lookups>,
    source: Source,
    operation: Operation,
    options: Options,
    lookup_id: String,
) -> Result<Value> {
    let preferences = Preferences::read();
    let options = Options {
        language: preferences.language,
        spoiler_level: preferences.spoiler_level,
        ..options
    };
    match lookups
        .run(&lookup_id, execute(source, &operation, &options))
        .await?
    {
        Reply::Candidates(drafts) => {
            let values = drafts
                .into_iter()
                .map(with_tag_origins)
                .collect::<Result<Vec<_>>>()?;
            Ok(Value::Array(values))
        }
        Reply::Detail(draft) => with_tag_origins(draft),
        Reply::Ids(ids) => Ok(serde_json::json!(ids)),
        Reply::Json(value) => Ok(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn cancellation_before_or_after_start_is_scoped_to_one_lookup() {
        let lookups = Lookups::default();
        lookups.cancel("early".into());
        assert_eq!(
            lookups.start("early").unwrap_err().code,
            "metadata_lookup_cancelled"
        );
        let running = lookups.start("active").unwrap();
        assert_eq!(
            lookups.start("active").unwrap_err().code,
            "metadata_lookup_duplicate"
        );
        lookups.cancel("active".into());
        running.await.unwrap();
    }
}
