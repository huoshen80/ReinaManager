use uuid::{Uuid, Variant};

/// IPC 保留原始字符串到验证完成，避免 Uuid 的宽松解析接受无连字符格式。
#[derive(Clone, Copy, Debug)]
pub struct EntityId(pub Uuid);

impl<'de> serde::Deserialize<'de> for EntityId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = <String as serde::Deserialize>::deserialize(deserializer)?;
        parse(&value).map(Self).map_err(serde::de::Error::custom)
    }
}

/// 业务身份只接受本项目生成的 RFC UUIDv7，不使用 nil 充当空选项。
pub fn validate(id: Uuid) -> Result<(), String> {
    if id.get_version_num() != 7 || id.get_variant() != Variant::RFC4122 {
        return Err("实体 ID 必须是 RFC UUIDv7".into());
    }
    Ok(())
}

pub fn parse(value: &str) -> Result<Uuid, String> {
    if value.len() != 36 {
        return Err("实体 ID 必须是完整的 UUIDv7".into());
    }
    let id = Uuid::parse_str(value).map_err(|_| "实体 ID 不是有效 UUIDv7".to_string())?;
    validate(id)?;
    if id.to_string() != value.to_ascii_lowercase() {
        return Err("实体 ID 必须使用带连字符的 UUIDv7 格式".into());
    }
    Ok(id)
}
