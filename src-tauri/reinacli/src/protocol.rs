use crate::identity::EntityId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{BufReader, Read};
use std::path::PathBuf;
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 2;
pub const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

fn id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Uuid, D::Error> {
    EntityId::deserialize(d).map(|id| id.0)
}

fn ids<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Uuid>, D::Error> {
    Vec::<EntityId>::deserialize(d).map(|ids| ids.into_iter().map(|id| id.0).collect())
}

fn optional_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Uuid>, D::Error> {
    Option::<EntityId>::deserialize(d).map(|id| id.map(|id| id.0))
}

/// 连接信息仅保存在当前用户的系统数据目录，便携版也不把令牌放在共享安装目录。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub version: u32,
    pub port: u16,
    pub token: String,
}

pub fn endpoint_path() -> Result<PathBuf, String> {
    Ok(reina_path::get_base_data_dir_for_mode(false)?.join("reinacli.json"))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub version: u32,
    pub token: String,
    pub request: Request,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GameListOptions {
    pub statuses: Vec<i32>,
    pub tags: Vec<String>,
    #[serde(default, deserialize_with = "optional_id")]
    pub collection_id: Option<Uuid>,
    #[serde(default, deserialize_with = "optional_id")]
    pub group_id: Option<Uuid>,
    pub game_type: Option<String>,
    pub sort: Option<String>,
    pub order: Option<String>,
    pub nsfw: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Ping,
    AppStatus,
    AppQuit,
    GameLaunch {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        elapsed: bool,
    },
    GameStop {
        #[serde(deserialize_with = "id")]
        id: Uuid,
    },
    GamesRunning,
    DatabaseBackup,
    DatabaseRestore {
        path: PathBuf,
        confirm: bool,
    },
    Metadata {
        operation: MetadataOperation,
        #[serde(skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        spoiler_level: Option<u8>,
    },
    StatsSummary,
    StatsGame {
        #[serde(deserialize_with = "id")]
        game_id: Uuid,
    },
    StatsSessions {
        #[serde(deserialize_with = "id")]
        game_id: Uuid,
        limit: u64,
        offset: u64,
    },
    StatsRecent {
        limit: u64,
        offset: u64,
    },
    StatsDistribution {
        #[serde(deserialize_with = "ids")]
        game_ids: Vec<Uuid>,
        start_date: String,
        end_date: String,
    },
    StatsAddSession {
        #[serde(deserialize_with = "id")]
        game_id: Uuid,
        start_time: i32,
        duration: i32,
    },
    StatsDeleteSession {
        #[serde(deserialize_with = "id")]
        session_id: Uuid,
    },
    Scan {
        path: String,
        max_depth: usize,
        scan_mode: String,
        scan_executables: bool,
    },
    Steam {
        exclude_existing: bool,
    },
    Savedata {
        #[serde(deserialize_with = "id")]
        game_id: Uuid,
    },
    GamesBindings {
        source: String,
    },
    GamesList {
        query: Option<String>,
        limit: u32,
        offset: u32,
        #[serde(default)]
        options: GameListOptions,
    },
    GameCreate {
        game: Value,
    },
    GamesImport {
        games: Value,
    },
    GamesDelete {
        #[serde(deserialize_with = "ids")]
        ids: Vec<Uuid>,
    },
    GameCollections {
        #[serde(deserialize_with = "id")]
        id: Uuid,
    },
    GameSetCollections {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        #[serde(deserialize_with = "ids")]
        collection_ids: Vec<Uuid>,
    },
    GameGet {
        #[serde(deserialize_with = "id")]
        id: Uuid,
    },
    GameUpdate {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        updates: Value,
    },
    CollectionsList {
        #[serde(default, deserialize_with = "optional_id")]
        parent_id: Option<Uuid>,
        #[serde(default)]
        sort: Option<String>,
        #[serde(default)]
        order: Option<String>,
    },
    CollectionCreate {
        name: String,
        #[serde(default, deserialize_with = "optional_id")]
        parent_id: Option<Uuid>,
    },
    CollectionRename {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        name: String,
    },
    CollectionGames {
        #[serde(deserialize_with = "id")]
        id: Uuid,
    },
    CollectionAdd {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        #[serde(deserialize_with = "ids")]
        game_ids: Vec<Uuid>,
    },
    CollectionRemove {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        #[serde(deserialize_with = "ids")]
        game_ids: Vec<Uuid>,
    },
    CollectionGet {
        #[serde(deserialize_with = "id")]
        id: Uuid,
    },
    CollectionUpdate {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        updates: Value,
    },
    CollectionDelete {
        #[serde(deserialize_with = "id")]
        id: Uuid,
    },
    CollectionSetGames {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        #[serde(deserialize_with = "ids")]
        game_ids: Vec<Uuid>,
    },
    CollectionReorder {
        #[serde(deserialize_with = "id")]
        id: Uuid,
        #[serde(deserialize_with = "ids")]
        game_ids: Vec<Uuid>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MetadataOperation {
    Search {
        query: String,
        source: String,
        limit: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sources: Vec<String>,
    },
    Get {
        source: String,
        external_id: String,
    },
    Resolve {
        picks: Vec<String>,
        expand: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Games,
    Collections,
    Statistics,
    All,
}

impl Request {
    pub fn change(&self) -> Option<Change> {
        match self {
            Self::GameUpdate { .. } | Self::GameCreate { .. } | Self::GamesImport { .. } => {
                Some(Change::Games)
            }
            Self::GamesDelete { .. } | Self::DatabaseRestore { .. } => Some(Change::All),
            Self::StatsAddSession { .. } | Self::StatsDeleteSession { .. } => {
                Some(Change::Statistics)
            }
            Self::GameSetCollections { .. }
            | Self::CollectionCreate { .. }
            | Self::CollectionRename { .. }
            | Self::CollectionAdd { .. }
            | Self::CollectionRemove { .. }
            | Self::CollectionUpdate { .. }
            | Self::CollectionDelete { .. }
            | Self::CollectionSetGames { .. }
            | Self::CollectionReorder { .. } => Some(Change::Collections),
            _ => None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Response {
    Ok { data: Value },
    Error { code: String, message: String },
}

impl Response {
    pub fn error(code: &str, message: impl Into<String>) -> Self {
        Self::Error {
            code: code.into(),
            message: message.into(),
        }
    }

    /// 写入已提交后不能因为完整聚合超过请求上限而丢弃结果。帧头仍为大端 u32。
    pub fn into_frame(self) -> Result<Vec<u8>, String> {
        let mut frame = vec![0; 4];
        serde_json::to_writer(&mut frame, &self).map_err(|e| e.to_string())?;
        let size = u32::try_from(frame.len() - 4).map_err(|_| "响应长度超出协议表示范围")?;
        frame[..4].copy_from_slice(&size.to_be_bytes());
        Ok(frame)
    }

    pub fn read_frame(mut reader: impl Read) -> Result<Self, String> {
        let mut header = [0; 4];
        reader
            .read_exact(&mut header)
            .map_err(|_| "等待结果失败或超时，操作可能已完成，请查询当前数据，勿直接重试写入")?;
        let size = u32::from_be_bytes(header);
        if size == 0 {
            return Err("响应大小无效；写操作结果请通过查询确认".into());
        }
        // 按实际到达的字节解析，不根据对端声明的长度预分配整帧。
        let mut body = reader.take(u64::from(size));
        let interrupted = "读取结果中断，请查询当前数据确认操作结果";
        let response = serde_json::from_reader(BufReader::new(&mut body)).map_err(|error| {
            if error.is_io() || error.is_eof() {
                interrupted
            } else {
                "主程序返回了无效响应，请确认客户端版本一致"
            }
        })?;
        // 即使已收到合法 JSON，提前断开的连接也不能视为完整响应。
        if body.limit() != 0 {
            return Err(interrupted.into());
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn game_details_can_exceed_the_request_limit() {
        let summary = "x".repeat(MAX_REQUEST_BYTES / 2);
        let frame = Response::Ok {
            data: json!({
                "id":42, "sources":[{"source":"vndb","data":{"summary":summary}}],
                "display":{"summary":summary}
            }),
        }
        .into_frame()
        .unwrap();
        let size = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
        assert_eq!(size, frame.len() - 4);
        assert!(size > MAX_REQUEST_BYTES);
        let Response::Ok { data } = Response::read_frame(&frame[..]).unwrap() else {
            panic!("超出请求上限的响应仍须保留写入结果");
        };
        assert_eq!(data["sources"][0]["data"]["summary"], summary);
        assert_eq!(data["display"]["summary"], summary);
    }

    #[test]
    fn rejects_incomplete_frames_even_if_json_is_valid() {
        let mut frame = Response::Ok {
            data: json!({"id":42}),
        }
        .into_frame()
        .unwrap();
        assert!(Response::read_frame(&frame[..2]).is_err());
        assert!(Response::read_frame(&frame[..frame.len() - 1]).is_err());
        for size in [0, u32::MAX] {
            frame[..4].copy_from_slice(&size.to_be_bytes());
            assert!(Response::read_frame(&frame[..]).is_err());
        }
    }
}
