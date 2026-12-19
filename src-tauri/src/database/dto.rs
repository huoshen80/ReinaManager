//! 数据传输对象 (DTO)
//!
//! 用于前后端数据交互的结构定义。
//! 重构后采用单表架构，元数据以 JSON 列形式嵌入 games 表。

use crate::entity::custom_data::CustomData;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// 辅助函数：支持 Option<Option<T>> 的反序列化
/// 用于区分"未提供字段"和"显式设为 null"
fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

/// 清洗空字符串为 None
///
/// 将 Option<String> 中的空字符串或仅包含空白字符的字符串转换为 None，
/// 使其符合 Rust 的 Option 语义：Some 代表有值，None 代表无值。
fn clean_option_string(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.trim().is_empty())
}

/// 清洗 Option<Option<String>> 中的空字符串
///
/// 用于 UpdateGameData，将内层的 Some("") 转换为 None，
/// 保持外层的 Some 表示"用户提供了这个字段"。
fn clean_double_option_string(s: Option<Option<String>>) -> Option<Option<String>> {
    s.map(|inner| inner.filter(|v| !v.trim().is_empty()))
}

/// 递归移除 JSON 中没有实际值的成员。
///
/// `false` 和 `0` 是有效元数据，必须保留；空数组和清洗后为空的对象不写入数据库。
fn clean_json_value(value: Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::String(value) => (!value.trim().is_empty()).then_some(Value::String(value)),
        Value::Array(values) => {
            let values: Vec<Value> = values.into_iter().filter_map(clean_json_value).collect();
            (!values.is_empty()).then_some(Value::Array(values))
        }
        Value::Object(values) => {
            let values: serde_json::Map<String, Value> = values
                .into_iter()
                .filter_map(|(key, value)| clean_json_value(value).map(|value| (key, value)))
                .collect();
            (!values.is_empty()).then_some(Value::Object(values))
        }
        value => Some(value),
    }
}

/// 清洗用户配置路径。原始变量表达式必须保留到实际 I/O 前再解析。
fn clean_local_path(value: String) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn clean_option_local_path(value: Option<String>) -> Option<String> {
    value.and_then(clean_local_path)
}

fn clean_double_option_local_path(value: Option<Option<String>>) -> Option<Option<String>> {
    value.map(|inner| inner.and_then(clean_local_path))
}

/// 清洗启动文件名；合法性由仓库基于最终字段组合统一校验。
fn clean_executable(value: String) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn clean_option_executable(value: Option<String>) -> Option<String> {
    value.and_then(clean_executable)
}

fn clean_double_option_executable(value: Option<Option<String>>) -> Option<Option<String>> {
    value.map(|inner| inner.and_then(clean_executable))
}

fn default_launch_type() -> String {
    "local".to_string()
}

/// 清洗 InsertGameData 中的空字符串
impl InsertGameData {
    /// 返回清洗后的数据，将空字符串转换为 None
    pub fn cleaned(mut self) -> Self {
        self.date = clean_option_string(self.date);
        self.localpath = clean_option_local_path(self.localpath);
        self.executable = clean_option_executable(self.executable);
        self.launch_type = self.launch_type.trim().to_string();
        self.steam_launch_id = clean_option_string(self.steam_launch_id);
        self.savepath = clean_option_local_path(self.savepath);
        self.sources = self
            .sources
            .into_iter()
            .map(UpsertGameSourceData::cleaned)
            .collect();
        self
    }
}

impl UpdateGameData {
    pub(crate) fn has_source_changes(&self) -> bool {
        self.upsert_sources
            .as_ref()
            .is_some_and(|sources| !sources.is_empty())
            || self
                .remove_sources
                .iter()
                .flatten()
                .any(|key| !key.trim().is_empty())
    }

    /// 判断是否指定了写入操作，不比较数据库旧值。显式清空也算修改，
    /// 刷新封面和标签清洗参数只能辅助来源写入，单独提供时没有效果。
    pub(crate) fn has_changes(&self) -> bool {
        self.custom_cover_path.is_some()
            || self.id_type.is_some()
            || self.date.is_some()
            || self.localpath.is_some()
            || self.executable.is_some()
            || self.launch_type.is_some()
            || self.steam_launch_id.is_some()
            || self.savepath.is_some()
            || self.autosave.is_some()
            || self.maxbackups.is_some()
            || self.clear.is_some()
            || self.le_launch.is_some()
            || self.magpie.is_some()
            || self.custom_data.is_some()
            || self.has_source_changes()
    }

    /// 返回清洗后的数据，将空字符串转换为 None
    pub fn cleaned(mut self) -> Self {
        self.date = clean_double_option_string(self.date);
        self.localpath = clean_double_option_local_path(self.localpath);
        self.executable = clean_double_option_executable(self.executable);
        self.launch_type = self
            .launch_type
            .map(|launch_type| launch_type.trim().to_string());
        self.steam_launch_id = clean_double_option_string(self.steam_launch_id);
        self.savepath = clean_double_option_local_path(self.savepath);
        self.upsert_sources = self.upsert_sources.map(|sources| {
            sources
                .into_iter()
                .map(UpsertGameSourceData::cleaned)
                .collect()
        });
        self.remove_sources = self.remove_sources.map(|sources| {
            sources
                .into_iter()
                .map(|source| source.trim().to_string())
                .filter(|source| !source.is_empty())
                .collect()
        });
        self
    }
}

impl UpsertGameSourceData {
    pub(crate) fn external_id(&self) -> Option<&str> {
        self.external_id.as_ref().and_then(Option::as_deref)
    }

    /// 在写入事务内补齐省略的绑定。单独解绑时保留快照，不能把新 ID 拼到旧作品资料上。
    pub(crate) fn merge_existing(&mut self, existing: &Self) {
        match &self.external_id {
            None if self.data.is_some() => self.external_id.clone_from(&existing.external_id),
            Some(None) if self.data.is_none() => self.data.clone_from(&existing.data),
            _ => {}
        }
    }

    fn cleaned(mut self) -> Self {
        self.source = self.source.trim().to_string();
        self.data = self.data.and_then(clean_json_value);
        self
    }
}

// ==================== 合集相关 DTO ====================

/// 用于插入合集的数据结构
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InsertCollectionData {
    pub name: String,
    pub parent_id: Option<i32>,
    pub sort_order: i32,
    pub icon: Option<String>,
}

/// 用于更新合集的数据结构
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateCollectionData {
    pub name: Option<String>,
    pub parent_id: Option<Option<i32>>,
    pub sort_order: Option<i32>,
    pub icon: Option<Option<String>>,
}

/// 清洗 InsertCollectionData 中的空字符串
impl InsertCollectionData {
    /// 返回清洗后的数据，将空字符串转换为 None
    pub fn cleaned(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.icon = self.icon.filter(|s| !s.trim().is_empty());
        self
    }
}

/// 清洗 UpdateCollectionData 中的空字符串
impl UpdateCollectionData {
    /// 返回清洗后的数据，将空字符串转换为 None
    pub fn cleaned(mut self) -> Self {
        if let Some(name) = self.name {
            self.name = Some(name.trim().to_string());
        }
        self.icon = self
            .icon
            .map(|inner| inner.filter(|s| !s.trim().is_empty()));
        self
    }
}

// ==================== 设置相关 DTO ====================

/// 用于更新设置的数据结构
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdateSettingsData {
    #[serde(default, deserialize_with = "double_option")]
    pub vndb_token: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub save_root_path: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub db_backup_path: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub install_root_path: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub le_path: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub magpie_path: Option<Option<String>>,
    pub default_le_launch: Option<bool>,
    pub default_magpie: Option<bool>,
}

/// 清洗 UpdateSettingsData 中的空字符串
impl UpdateSettingsData {
    /// 返回清洗后的数据，将空字符串转换为 None
    pub fn cleaned(mut self) -> Self {
        self.vndb_token = clean_double_option_string(self.vndb_token);
        self.save_root_path = clean_double_option_local_path(self.save_root_path);
        self.db_backup_path = clean_double_option_local_path(self.db_backup_path);
        self.install_root_path = clean_double_option_local_path(self.install_root_path);
        self.le_path = clean_double_option_local_path(self.le_path);
        self.magpie_path = clean_double_option_local_path(self.magpie_path);
        self
    }
}

/// 单个外部元数据源。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameSourceData {
    pub source: String,
    pub external_id: Option<String>,
    pub data: Option<Value>,
}

/// 外部元数据源写入参数。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpsertGameSourceData {
    pub source: String,
    /// 更新时省略沿用原绑定，显式 null 解除绑定。新增时省略表示没有绑定。
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub external_id: Option<Option<String>>,
    /// 仅传非空 ID 时只补充缺失来源；单独解绑保留已有快照。删除使用 remove_sources。
    pub data: Option<Value>,
}

/// 完整游戏聚合读取 DTO。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FullGameData {
    /// 仅供读取的派生值，编辑与保存仍使用原始来源和自定义字段。
    #[serde(default)]
    pub display: super::display::LocalDisplay,
    pub custom_cover: Option<String>,
    #[serde(default)]
    pub cloud_covers: std::collections::HashMap<String, String>,
    pub id: i32,
    pub id_type: String,
    pub date: Option<String>,
    pub localpath: Option<String>,
    pub executable: Option<String>,
    pub launch_type: String,
    pub steam_launch_id: Option<String>,
    pub savepath: Option<String>,
    pub autosave: Option<i32>,
    pub maxbackups: Option<i32>,
    pub clear: Option<i32>,
    pub le_launch: Option<i32>,
    pub magpie: Option<i32>,
    pub custom_data: Option<CustomData>,
    pub sources: Vec<GameSourceData>,
    pub created_at: Option<i32>,
    pub updated_at: Option<i32>,
}

/// 用于插入游戏聚合的数据结构。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InsertGameData {
    pub id_type: String,

    // === 核心状态 ===
    pub date: Option<String>,
    pub localpath: Option<String>,
    pub executable: Option<String>,
    #[serde(default = "default_launch_type")]
    pub launch_type: String,
    pub steam_launch_id: Option<String>,
    pub savepath: Option<String>,
    pub autosave: Option<i32>,
    pub maxbackups: Option<i32>,
    pub clear: Option<i32>,
    pub le_launch: Option<i32>,
    pub magpie: Option<i32>,

    pub custom_data: Option<CustomData>,
    #[serde(default)]
    pub sources: Vec<UpsertGameSourceData>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchOperationError {
    pub index: usize,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchOperationResult {
    pub total: usize,
    pub success: usize,
    pub failed: usize,
    pub ids: Vec<i32>,
    pub games: Vec<FullGameData>,
    pub errors: Vec<BatchOperationError>,
}

/// 用于更新游戏聚合的数据结构。
///
/// 所有字段均为 Option，允许部分更新。
/// 使用 Option<Option<T>> 来区分"未提供"和"设为 null"。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateGameData {
    /// 未提供时保留，null 时移除，路径值由保存工作流读取并登记正式资产。
    #[serde(default, deserialize_with = "double_option")]
    pub custom_cover_path: Option<Option<String>>,
    pub id_type: Option<String>,

    // === 核心状态 ===
    #[serde(default, deserialize_with = "double_option")]
    pub date: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub localpath: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub executable: Option<Option<String>>,
    pub launch_type: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub steam_launch_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub savepath: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub autosave: Option<Option<i32>>,
    #[serde(default, deserialize_with = "double_option")]
    pub maxbackups: Option<Option<i32>>,
    #[serde(default, deserialize_with = "double_option")]
    pub clear: Option<Option<i32>>,
    #[serde(default, deserialize_with = "double_option")]
    pub le_launch: Option<Option<i32>>,
    #[serde(default, deserialize_with = "double_option")]
    pub magpie: Option<Option<i32>>,
    #[serde(default, deserialize_with = "double_option")]
    pub custom_data: Option<Option<CustomData>>,
    /// 仅强刷本次写入完整元数据的来源，批量更新默认复用。
    #[serde(default)]
    pub refresh_source_covers: bool,
    pub upsert_sources: Option<Vec<UpsertGameSourceData>>,
    /// 只在本次更新事务内重算 Kun 标签，归属与关联不入库。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tag_origins: Vec<reina_metadata::tags::TagOrigin<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tag_refs: Vec<reina_metadata::Record<String>>,
    pub remove_sources: Option<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::{
        UpsertGameSourceData, clean_double_option_local_path, clean_json_value, clean_local_path,
    };
    use serde_json::json;

    #[test]
    fn custom_cover_path_distinguishes_keep_remove_and_replace() {
        let read = |value| {
            serde_json::from_value::<super::UpdateGameData>(value)
                .unwrap()
                .custom_cover_path
        };
        assert_eq!(read(json!({})), None);
        assert_eq!(read(json!({"custom_cover_path": null})), Some(None));
        assert_eq!(
            read(json!({"custom_cover_path": "E:/selected.png"})),
            Some(Some("E:/selected.png".into()))
        );
    }

    #[test]
    fn clean_json_value_removes_empty_values_recursively() {
        let cleaned = clean_json_value(json!({
            "null": null,
            "empty_string": "",
            "blank_string": "   ",
            "empty_array": [],
            "empty_object": {},
            "nested": {
                "empty": null,
                "name": "有效值"
            },
            "items": [null, "", [], {}, "标签", 0, false],
            "zero": 0,
            "false": false
        }));

        assert_eq!(
            cleaned,
            Some(json!({
                "nested": {
                    "name": "有效值"
                },
                "items": ["标签", 0, false],
                "zero": 0,
                "false": false
            }))
        );
    }

    #[test]
    fn source_patch_preserves_omitted_id_through_serialization() {
        let existing: UpsertGameSourceData = serde_json::from_value(json!({
            "source":"vndb", "external_id":"v4", "data":{"name":"旧资料"}
        }))
        .unwrap();
        for (mut patch, expected) in [
            (json!({"source":"vndb"}), Some("v4")),
            (json!({"source":"vndb","external_id":null}), None),
            (json!({"source":"vndb","external_id":"v5"}), Some("v5")),
        ] {
            patch["data"] = json!({"name":"新资料"});
            let source: UpsertGameSourceData = serde_json::from_value(patch).unwrap();
            let mut decoded: UpsertGameSourceData =
                serde_json::from_value(serde_json::to_value(source).unwrap()).unwrap();
            decoded.merge_existing(&existing);
            assert_eq!(decoded.external_id(), expected);
            assert_eq!(decoded.data, Some(json!({"name":"新资料"})));
        }
    }

    #[test]
    fn source_cleaner_removes_data_without_effective_fields() {
        let source = UpsertGameSourceData {
            source: " vndb ".to_string(),
            external_id: Some(Some("v1".to_string())),
            data: Some(json!({
                "tags": [],
                "aliases": null,
                "developer": ""
            })),
        }
        .cleaned();

        assert_eq!(source.source, "vndb");
        assert_eq!(source.external_id, Some(Some("v1".to_string())));
        assert_eq!(source.data, None);
    }

    #[test]
    fn clean_local_path_only_trims_outer_whitespace() {
        assert_eq!(
            clean_local_path("  %GAME_ROOT%\\Aster\\  ".to_string()),
            Some("%GAME_ROOT%\\Aster\\".to_string())
        );
    }

    #[test]
    fn clean_local_path_preserves_root_and_explicit_null() {
        #[cfg(windows)]
        let root = r"E:\";
        #[cfg(not(windows))]
        let root = "/";

        assert_eq!(clean_local_path(root.to_string()), Some(root.to_string()));
        assert_eq!(clean_double_option_local_path(Some(None)), Some(None));
    }
}
