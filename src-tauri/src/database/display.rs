//! 已入库游戏的本地展示规则，仅使用数据库聚合和本次请求的来源偏好。
use super::dto::GameSourceData;
use crate::entity::custom_data::CustomData;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct SourcePriorities {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub title: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    image: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    summary: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    developer: Vec<String>,
}

// 与设置页共用默认值，避免无界面启动时出现另一套回退顺序。
pub(crate) static DEFAULT_PRIORITIES: LazyLock<SourcePriorities> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../src/metadata/data/sourcePriorities.json"
    ))
    .expect("来源优先级配置无效")
});

pub(super) fn normalized_order(order: &[String], defaults: &[String]) -> Vec<String> {
    let mut result = Vec::with_capacity(defaults.len());
    for key in order.iter().chain(defaults) {
        if defaults.contains(key) && !result.contains(key) {
            result.push(key.clone());
        }
    }
    result
}

impl SourcePriorities {
    pub(super) fn normalized(self) -> Self {
        let base = &*DEFAULT_PRIORITIES;
        if self == *base {
            return self;
        }
        Self {
            title: normalized_order(&self.title, &base.title),
            image: normalized_order(&self.image, &base.image),
            summary: normalized_order(&self.summary, &base.summary),
            developer: normalized_order(&self.developer, &base.developer),
        }
    }
}

const SCORE_SOURCES: [&str; 5] = ["bgm", "erogamescape", "vndb", "hikarinagi", "kun"];
// 不同字段的可用来源和显示次序不同，不能直接按照数据库的来源排序合并。
const TAG_SOURCES: [&str; 6] = ["bgm", "hikarinagi", "dlsite", "erogamescape", "vndb", "kun"];
const ALIAS_SOURCES: [&str; 5] = ["bgm", "vndb", "hikarinagi", "kun", "ymgal"];
const TITLE_SOURCES: [&str; 3] = ["vndb", "kun", "hikarinagi"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalDisplay {
    pub search_names: Vec<String>,
    #[serde(rename = "sourceScores")]
    pub source_scores: BTreeMap<String, f64>,
    pub image_sources: Vec<String>,
    pub summary_sources: Vec<String>,
    pub developers: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_cn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average_hours: Option<f64>,

    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    pub all_titles: Vec<String>,
    pub nsfw: bool,
}

impl LocalDisplay {
    #[cfg(test)]
    fn resolve(id_type: &str, sources: &[GameSourceData], custom: Option<&CustomData>) -> Self {
        Self::resolve_with(id_type, sources, custom, &DEFAULT_PRIORITIES)
    }

    pub(super) fn resolve_with(
        id_type: &str,
        sources: &[GameSourceData],
        custom: Option<&CustomData>,
        priorities: &SourcePriorities,
    ) -> Self {
        let data = |key: &str| sources.iter().find(|s| s.source == key)?.data.as_ref();
        let mixed = id_type == "mixed";
        let primary = primary_source(id_type, sources);
        let merge = |key: &str, order: &[&str], extra: Option<&Vec<String>>| {
            let mut seen = HashSet::new();
            order
                .iter()
                .copied()
                .filter(|source| mixed || primary == Some(*source))
                .filter_map(data)
                .filter_map(|value| value.get(key)?.as_array())
                .flatten()
                .filter_map(Value::as_str)
                .chain(extra.into_iter().flatten().map(String::as_str))
                .filter(|value| seen.insert(*value))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let tags = merge("tags", &TAG_SOURCES, custom.and_then(|c| c.tags.as_ref()));
        let aliases = merge(
            "aliases",
            &ALIAS_SOURCES,
            custom.and_then(|c| c.aliases.as_ref()),
        );
        let all_titles = merge("all_titles", &TITLE_SOURCES, None);
        let nsfw = custom
            .and_then(|c| c.nsfw)
            .or_else(|| primary.and_then(data)?.get("nsfw")?.as_bool())
            .unwrap_or_else(|| infer_nsfw(&tags));
        let eligible = |key: &str| mixed || primary == Some(key);
        let source_scores: BTreeMap<_, _> = SCORE_SOURCES
            .into_iter()
            .filter_map(|key| Some((key.to_owned(), data(key)?["score"].as_f64()?)))
            .collect();
        let score = SCORE_SOURCES
            .into_iter()
            .filter(|k| eligible(k))
            .find_map(|key| source_scores.get(key).copied());
        let rank = data("bgm")
            .filter(|_| eligible("bgm"))
            .and_then(|v| v["rank"].as_f64());
        let average_hours = ["vndb", "kun"]
            .into_iter()
            .filter(|k| eligible(k))
            .find_map(|key| data(key)?["average_hours"].as_f64());
        let mut display = Self {
            tags,
            aliases,
            all_titles,
            nsfw,
            search_names: search_names(sources, custom),
            source_scores,
            score,
            rank,
            average_hours,
            ..Default::default()
        };
        display.select(id_type, sources, custom, priorities);
        display
    }

    fn select(
        &mut self,
        id_type: &str,
        sources: &[GameSourceData],
        custom: Option<&CustomData>,
        order: &SourcePriorities,
    ) {
        let data = |key: &str| sources.iter().find(|s| s.source == key)?.data.as_ref();
        let mixed = id_type == "mixed";
        let primary = primary_source(id_type, sources);

        let text = |key: &str, field: &str| {
            let value = data(key)?.get(field)?.as_str()?;
            (!value.trim().is_empty()).then_some(value)
        };
        let field = |keys: &[String], name: &str| {
            keys.iter()
                .filter(|k| mixed || primary == Some(k.as_str()))
                .find_map(|k| text(k, name))
                .map(str::to_owned)
        };
        let (name, name_cn) = source_titles(mixed, primary, &order.title, |source, chinese| {
            text(source, if chinese { "name_cn" } else { "name" })
        });
        self.name = if !mixed && primary.is_none() {
            custom.and_then(|c| c.name.clone())
        } else {
            name.map(str::to_owned)
        };
        self.name_cn = name_cn.map(str::to_owned);
        self.summary = custom
            .and_then(|c| c.summary.clone())
            .filter(|v| !v.is_empty())
            .or_else(|| field(&order.summary, "summary"));
        self.developer = custom
            .and_then(|c| c.developer.clone())
            .filter(|v| !v.is_empty())
            .or_else(|| field(&order.developer, "developer"));
        // 编辑候选只传来源键，长简介和封面 URL 可直接从原始记录读取。
        let options = |keys: &[String], field: &str| {
            keys.iter()
                .filter(|k| text(k, field).is_some())
                .cloned()
                .collect::<Vec<_>>()
        };
        self.image_sources = options(&order.image, "image");
        self.summary_sources = options(&order.summary, "summary");
        self.developers.clear();
        for key in &order.developer {
            if let Some(value) = text(key, "developer").map(str::trim)
                && !self.developers.iter().any(|v| v == value)
            {
                self.developers.push(value.to_owned());
            }
        }
        self.image_source = if mixed {
            custom
                .and_then(|c| c.cover_source.as_ref())
                .and_then(|source| serde_json::to_value(source).ok())
                .and_then(|v| v.as_str().map(str::to_owned))
                .filter(|key| self.image_sources.contains(key))
                .or_else(|| self.image_sources.first().cloned())
        } else {
            self.image_sources
                .iter()
                .find(|k| Some(k.as_str()) == primary)
                .cloned()
        };
        self.image = self
            .image_source
            .as_deref()
            .and_then(|key| text(key, "image"))
            .map(str::to_owned);
    }
}

// 名称排序只读取标题投影，与完整展示使用同样的逐字段回退。
pub(super) fn source_titles<'a>(
    mixed: bool,
    primary: Option<&str>,
    priority: &[String],
    lookup: impl Fn(&str, bool) -> Option<&'a str>,
) -> (Option<&'a str>, Option<&'a str>) {
    let field = |chinese: bool| {
        priority
            .iter()
            .filter(|key| mixed || primary == Some(key.as_str()))
            .filter(|key| !chinese || !matches!(key.as_str(), "dlsite" | "erogamescape"))
            .find_map(|key| lookup(key, chinese).filter(|name| !name.trim().is_empty()))
    };
    (field(false), field(true))
}

pub(super) fn display_name<'a>(
    custom: Option<&'a str>,
    name: Option<&'a str>,
    name_cn: Option<&'a str>,
    use_cn: bool,
    prefer_original: bool,
) -> Option<&'a str> {
    custom
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .or_else(|| {
            if prefer_original {
                name.or(name_cn)
            } else if use_cn {
                name_cn.or(name)
            } else {
                name
            }
        })
        .map(str::trim)
}

// 搜索覆盖所有已绑定来源，不能因用户切换展示顺序而丢失原名或别名。
fn search_names(sources: &[GameSourceData], custom: Option<&CustomData>) -> Vec<String> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |name: &str| {
        let name = name.trim();
        if !name.is_empty() && seen.insert(name.to_owned()) {
            names.push(name.to_owned());
        }
    };
    if let Some(c) = custom {
        if let Some(name) = &c.name {
            add(name);
        }
        for alias in c.aliases.iter().flatten() {
            add(alias);
        }
    }
    for value in sources.iter().filter_map(|s| s.data.as_ref()) {
        for key in ["name", "name_cn"] {
            if let Some(name) = value[key].as_str() {
                add(name);
            }
        }
        for key in ["aliases", "all_titles"] {
            for name in value[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                add(name);
            }
        }
    }
    names
}

fn primary_source<'a>(id_type: &'a str, sources: &'a [GameSourceData]) -> Option<&'a str> {
    primary_from_complete_sources(
        id_type,
        sources
            .iter()
            .filter(|s| s.data.is_some())
            .map(|s| s.source.as_str()),
    )
}

pub(super) fn primary_from_complete_sources<'a>(
    id_type: &'a str,
    mut keys: impl Iterator<Item = &'a str> + Clone,
) -> Option<&'a str> {
    match id_type {
        "mixed" => DEFAULT_PRIORITIES
            .title
            .iter()
            .map(String::as_str)
            .find(|key| keys.clone().any(|s| s == *key)),
        "custom" | "Whitecloud" | "Playnite" => None,
        key if DEFAULT_PRIORITIES.title.iter().any(|k| k == key) => Some(key),
        // 兼容历史来源类型，只选第一个有完整数据且当前支持的来源。
        _ => keys.find(|key| DEFAULT_PRIORITIES.title.iter().any(|k| k == key)),
    }
}

fn infer_nsfw(tags: &[String]) -> bool {
    tags.iter().any(|tag| tag.contains("R18") || tag == "拔作")
        || (!tags.is_empty()
            && tags
                .iter()
                .all(|tag| !tag.is_empty() && tag.is_ascii() && tag != "No Sexual Content"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source(key: &str, data: Value) -> GameSourceData {
        GameSourceData {
            source: key.into(),
            external_id: Some("1".into()),
            data: (!data.is_null()).then_some(data),
        }
    }

    #[test]
    fn mixed_keeps_field_specific_order_and_appends_custom_values() {
        let sources = [
            source(
                "kun",
                json!({"tags":["共同","K"],"aliases":["K"],"all_titles":["K","共同"]}),
            ),
            source("ymgal", json!({"tags":["忽略"],"aliases":["Y"]})),
            source(
                "vndb",
                json!({"tags":["V"],"aliases":["V"],"all_titles":["共同","V"]}),
            ),
            source(
                "hikarinagi",
                json!({"tags":["H"],"aliases":["H"],"all_titles":["K","English"]}),
            ),
            source(
                "bgm",
                json!({"tags":["共同"],"aliases":["B"],"all_titles":["忽略"],"nsfw":false}),
            ),
        ];
        let custom = CustomData {
            tags: Some(vec!["V".into(), "R18".into()]),
            aliases: Some(vec!["K".into(), "自定义".into()]),
            ..Default::default()
        };
        let result = LocalDisplay::resolve("mixed", &sources, Some(&custom));
        assert_eq!(result.tags, ["共同", "H", "V", "K", "R18"]);
        assert_eq!(result.aliases, ["B", "V", "H", "K", "Y", "自定义"]);
        assert_eq!(result.all_titles, ["共同", "V", "K", "English"]);
        assert!(result.search_names.iter().any(|name| name == "English"));
        assert!(!result.nsfw);
        let single = LocalDisplay::resolve("vndb", &sources, Some(&custom));
        assert_eq!(single.tags, ["V", "R18"]);
        assert_eq!(single.aliases, ["V", "K", "自定义"]);
        assert_eq!(single.all_titles, ["共同", "V"]);
        assert!(single.nsfw);
        let local = LocalDisplay::resolve("custom", &sources, Some(&custom));
        assert!(local.all_titles.is_empty());
        assert_eq!(local.aliases, ["K", "自定义"]);
    }

    #[test]
    fn id_only_records_do_not_supply_display_fields_or_hide_explicit_flags() {
        let sources = [
            source("bgm", Value::Null),
            source("vndb", json!({"tags":["No Sexual Content"],"nsfw":true})),
        ];
        let local = LocalDisplay::resolve("bgm", &sources, None);
        assert!(local.tags.is_empty());
        assert!(!local.nsfw);
        assert!(LocalDisplay::resolve("mixed", &sources, None).nsfw);
        let custom = CustomData {
            nsfw: Some(false),
            ..Default::default()
        };
        assert!(!LocalDisplay::resolve("mixed", &sources, Some(&custom)).nsfw);
        assert!(!infer_nsfw(&["No Sexual Content".into(), "Drama".into()]));
        assert!(infer_nsfw(&["Drama".into()]));
    }

    #[test]
    fn mixed_preferences_preserve_explicit_overrides_and_independent_fallbacks() {
        let sources = [
            source(
                "vndb",
                json!({"name":"Original","name_cn":" ","developer":" Dev ","image":"v","summary":"V","average_hours":0,"score":8}),
            ),
            source(
                "bgm",
                json!({"name":"B","name_cn":"译名","image":"b","developer":"Dev","summary":"B","score":0,"rank":3}),
            ),
            source("kun", json!({"image":" ","average_hours":30})),
        ];
        let custom = CustomData {
            cover_source: Some(crate::entity::custom_data::SourceType::Bgm),
            summary: Some("自定义".into()),
            ..Default::default()
        };
        let mut display = LocalDisplay::resolve("mixed", &sources, Some(&custom));
        assert_eq!(display.name.as_deref(), Some("B"));
        let prefs: SourcePriorities = serde_json::from_value(
            json!({"title":["unknown","vndb","vndb"],"image":["kun","vndb"],"summary":["vndb"]}),
        )
        .unwrap();
        display.select("mixed", &sources, Some(&custom), &prefs.normalized());
        assert_eq!(display.name.as_deref(), Some("Original"));
        assert_eq!(display.name_cn.as_deref(), Some("译名"));
        assert_eq!(display.summary.as_deref(), Some("自定义"));
        assert_eq!(display.summary_sources, ["vndb", "bgm"]);
        assert_eq!(display.developers, ["Dev"]);
        assert_eq!(display.image_sources, ["vndb", "bgm"]);
        assert_eq!(display.image.as_deref(), Some("b"));
        assert_eq!(display.image_source.as_deref(), Some("bgm"));
        assert_eq!(display.score, Some(0.0));
        assert_eq!(display.rank, Some(3.0));
        assert_eq!(display.average_hours, Some(0.0));
        assert_eq!(display.source_scores["vndb"], 8.0);
    }

    #[test]
    fn single_source_search_keeps_other_titles_without_leaking_display_fields() {
        let sources = [
            source("vndb", json!({"name":"V","image":"v","aliases":["V"]})),
            source(
                "bgm",
                json!({"name":"B","rank":1,"score":9,"summary":"B","aliases":["别名"]}),
            ),
        ];
        let custom = CustomData {
            name: Some("备注".into()),
            developer: Some("自定义".into()),
            cover_source: Some(crate::entity::custom_data::SourceType::Bgm),
            ..Default::default()
        };
        let display = LocalDisplay::resolve("vndb", &sources, Some(&custom));
        assert_eq!(display.search_names, ["备注", "V", "B", "别名"]);
        assert_eq!(display.aliases, ["V"]);
        assert_eq!(display.image.as_deref(), Some("v"));
        assert_eq!(display.developer.as_deref(), Some("自定义"));
        assert_eq!(display.score, None);
        assert_eq!(display.rank, None);
        assert_eq!(display.summary, None);
        let legacy = LocalDisplay::resolve("Playnite", &sources, Some(&custom));
        assert_eq!(legacy.name.as_deref(), Some("备注"));
        assert_eq!(legacy.image, None);
    }
}
