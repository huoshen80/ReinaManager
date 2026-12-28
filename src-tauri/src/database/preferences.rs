//! 原生端和 GUI 共用的偏好。批量操作开始时取快照，不持锁等待数据库或网络。
use super::display::SourcePriorities;
use super::repository::games_repository::NameDisplayPreferences;
use crate::metadata::Source;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Preferences {
    #[serde(rename = "mixedEnabledSources", alias = "mixedSources")]
    pub mixed_sources: Vec<Source>,
    pub spoiler_level: u8,
    pub source_priority_overrides: SourcePriorities,
    pub prefer_original_name: bool,
    pub language: String,
    pub proxy_url: String,
    pub bangumi_ech_enabled: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            mixed_sources: vec![Source::Vndb, Source::Hikarinagi],
            spoiler_level: 0,
            source_priority_overrides: SourcePriorities::default(),
            prefer_original_name: false,
            language: "zh-CN".into(),
            proxy_url: String::new(),
            bangumi_ech_enabled: false,
        }
    }
}

static CURRENT: LazyLock<RwLock<Preferences>> = LazyLock::new(Default::default);

impl Preferences {
    pub fn read() -> Self {
        CURRENT.read().clone()
    }
    pub(super) fn publish(self) {
        *CURRENT.write() = self;
    }
    pub(crate) fn validate(&self) -> Result<(), String> {
        let sources = &self.mixed_sources;
        if !(2..=4).contains(&sources.len())
            || sources
                .iter()
                .enumerate()
                .any(|(i, k)| sources[..i].contains(k))
        {
            return Err("混合来源须为 2 至 4 个不同来源".into());
        }
        if self.spoiler_level > 2 {
            return Err("剧透等级超出范围".into());
        }
        if !matches!(
            self.language.as_str(),
            "zh-CN" | "zh-TW" | "en-US" | "ja-JP"
        ) {
            return Err("不支持的语言".into());
        }
        Ok(())
    }
}

pub(crate) struct DisplaySettings {
    pub language: String,
    pub priorities: SourcePriorities,
    pub prefer_original_name: bool,
}
impl DisplaySettings {
    pub fn read() -> Self {
        let prefs = CURRENT.read();
        Self {
            language: prefs.language.clone(),
            priorities: prefs.source_priority_overrides.clone().normalized(),
            prefer_original_name: prefs.prefer_original_name,
        }
    }
    pub fn names(&self) -> NameDisplayPreferences {
        NameDisplayPreferences {
            source_priority: self.priorities.title.clone(),
            prefer_original_name: self.prefer_original_name,
        }
    }
}
