use crate::database::dto::UpdateSettingsData;
use crate::database::preferences::Preferences;
use crate::database::repository::settings_repository::SettingsRepository;
use crate::entity::user;
use crate::network::update_network_config;
use sea_orm::DatabaseConnection;
use serde_json::Value;
use std::{collections::HashMap, fs, io, path::Path, sync::Arc};
use tauri::AppHandle;
use tauri_plugin_store::{Store, StoreExt, resolve_store_path};

pub(crate) async fn get_all_settings_data(db: &DatabaseConnection) -> Result<user::Model, String> {
    SettingsRepository::get_all_settings(db)
        .await
        .map_err(|e| format!("获取所有设置失败: {}", e))
}

pub(crate) async fn update_settings_data(
    db: &DatabaseConnection,
    data: UpdateSettingsData,
) -> Result<(), String> {
    let data = data.cleaned();
    SettingsRepository::update_settings(db, data)
        .await
        .map_err(|e| format!("更新设置失败: {e}"))
}

const KEY: &str = "metadata_preferences";
const SETTINGS: &str = "settings.json";
static WRITE: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

fn decode(value: Value) -> Result<Preferences, String> {
    let mut prefs: Preferences = serde_json::from_value(value).map_err(|e| e.to_string())?;
    prefs.validate()?;
    prefs.proxy_url = prefs.proxy_url.trim().to_owned();
    if !prefs.proxy_url.is_empty() {
        let url = tauri::Url::parse(&prefs.proxy_url).map_err(|_| "代理地址无效")?;
        if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
            return Err("代理地址无效".into());
        }
        tauri_plugin_http::reqwest::Proxy::all(&prefs.proxy_url).map_err(|_| "代理地址无效")?;
    }
    Ok(prefs)
}

// 插件会忽略加载错误并在退出时保存，必须先确认文件可读且内容有效。
fn read_settings(path: &Path) -> io::Result<HashMap<String, Value>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => return Err(error),
    };
    match serde_json::from_slice(&bytes) {
        Ok(settings) => Ok(settings),
        Err(error) => {
            let backup = path.with_extension(format!("json.{}.broken", uuid::Uuid::now_v7()));
            fs::rename(path, &backup)?;
            log::warn!("设置文件损坏，已保留在 {}: {error}", backup.display());
            Ok(HashMap::new())
        }
    }
}

pub(crate) fn load_device_preferences(
    app: &AppHandle,
) -> Result<Arc<Store<tauri::Wry>>, Box<dyn std::error::Error>> {
    let path = resolve_store_path(app, SETTINGS)?;
    let settings = read_settings(&path)?;
    let store = app
        .store_builder(SETTINGS)
        .create_new()
        .disable_auto_save()
        .defaults(settings)
        .build()?;
    let prefs = initialize(store.get(KEY).as_ref(), Value::Null)?;
    if !prefs.proxy_url.is_empty() || prefs.bangumi_ech_enabled {
        update_network_config(&prefs.proxy_url, prefs.bangumi_ech_enabled)?;
    }
    prefs.publish();
    Ok(store)
}

// 仅恢复历史数据时逐字段容错，普通写入仍严格校验整份配置。
fn initialize(saved: Option<&Value>, browser: Value) -> Result<Preferences, String> {
    let mut fields = serde_json::to_value(Preferences::default()).map_err(|e| e.to_string())?;
    for (key, value) in fields.as_object_mut().ok_or("无效的默认偏好")? {
        for source in saved.into_iter().chain([&browser]) {
            let Some(candidate) = source.get(key).or_else(|| {
                if key == "mixedEnabledSources" {
                    source.get("mixedSources")
                } else {
                    None
                }
            }) else {
                continue;
            };
            if decode(serde_json::json!({(key): candidate})).is_ok() {
                *value = candidate.clone();
                break;
            }
            log::warn!("忽略无效的共享偏好字段 {key}");
        }
    }
    decode(fields)
}

pub(crate) enum PreferenceWrite {
    Initialize(Value),
    Save(Value),
}

pub(crate) fn save_preferences_data(
    app: &AppHandle,
    request: PreferenceWrite,
) -> Result<Preferences, String> {
    let _guard = WRITE.lock();
    let store = app.store(SETTINGS).map_err(|e| e.to_string())?;
    let old = store.get(KEY);
    let next = match request {
        PreferenceWrite::Initialize(legacy) => initialize(old.as_ref(), legacy)?,
        PreferenceWrite::Save(value) => decode(value)?,
    };
    let value = serde_json::to_value(&next).map_err(|e| e.to_string())?;
    let previous = Preferences::read();
    let changed = next.proxy_url != previous.proxy_url
        || next.bangumi_ech_enabled != previous.bangumi_ech_enabled;
    if changed {
        update_network_config(&next.proxy_url, next.bangumi_ech_enabled)?;
    }
    if old.as_ref() != Some(&value) {
        store.set(KEY, value);
        if let Err(error) = store.save() {
            if let Some(old) = old {
                store.set(KEY, old);
            } else {
                store.delete(KEY);
            }
            if changed {
                let _ = update_network_config(&previous.proxy_url, previous.bangumi_ech_enabled);
            }
            return Err(error.to_string());
        }
    }
    next.clone().publish();
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn browser_migration_fills_missing_fields_without_replacing_native_choices() {
        let saved =
            json!({"language":"ja-JP","proxyUrl":"","mixedSources":["bgm","kun"],"spoilerLevel":0});
        let browser = json!({"language":"en-US","proxyUrl":"http://localhost:8000","mixedEnabledSources":["bgm","vndb"],"spoilerLevel":2,"preferOriginalName":true,"sourcePriorityOverrides":{"title":["kun"]}});
        let prefs = initialize(Some(&saved), browser).unwrap();
        assert_eq!(prefs.language, "ja-JP");
        assert!(prefs.proxy_url.is_empty());
        assert!(!prefs.bangumi_ech_enabled);
        assert!(
            initialize(Some(&json!({"bangumiEchEnabled":true})), Value::Null)
                .unwrap()
                .bangumi_ech_enabled
        );
        assert_eq!(prefs.spoiler_level, 0);
        assert!(prefs.prefer_original_name);
        assert_eq!(prefs.source_priority_overrides.title, ["kun"]);
        let stored = serde_json::to_value(prefs).unwrap();
        assert_eq!(stored["mixedEnabledSources"], json!(["bgm", "kun"]));
        let again = initialize(Some(&stored), json!({"preferOriginalName":false})).unwrap();
        assert_eq!(serde_json::to_value(again).unwrap(), stored);
    }
}
