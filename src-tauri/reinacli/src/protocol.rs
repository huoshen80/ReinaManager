use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{BufReader, Read};
use std::path::PathBuf;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 8 * 1024 * 1024;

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
    pub collection_id: Option<i32>,
    pub group_id: Option<i32>,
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
        id: i32,
        elapsed: bool,
    },
    GameStop {
        id: i32,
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
        game_id: i32,
    },
    StatsSessions {
        game_id: i32,
        limit: u64,
        offset: u64,
    },
    StatsRecent {
        limit: u64,
        offset: u64,
    },
    StatsDistribution {
        game_ids: Vec<i32>,
        start_date: String,
        end_date: String,
    },
    StatsAddSession {
        game_id: i32,
        start_time: i32,
        duration: i32,
    },
    StatsDeleteSession {
        session_id: i32,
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
        game_id: i32,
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
        ids: Vec<i32>,
    },
    GameCollections {
        id: i32,
    },
    GameSetCollections {
        id: i32,
        collection_ids: Vec<i32>,
    },
    GameGet {
        id: i32,
    },
    GameUpdate {
        id: i32,
        updates: Value,
    },
    CollectionsList {
        parent_id: Option<i32>,
        #[serde(default)]
        sort: Option<String>,
        #[serde(default)]
        order: Option<String>,
    },
    CollectionCreate {
        name: String,
        parent_id: Option<i32>,
    },
    CollectionRename {
        id: i32,
        name: String,
    },
    CollectionGames {
        id: i32,
    },
    CollectionAdd {
        id: i32,
        game_ids: Vec<i32>,
    },
    CollectionRemove {
        id: i32,
        game_ids: Vec<i32>,
    },
    CollectionGet {
        id: i32,
    },
    CollectionUpdate {
        id: i32,
        updates: Value,
    },
    CollectionDelete {
        id: i32,
    },
    CollectionSetGames {
        id: i32,
        game_ids: Vec<i32>,
    },
    CollectionReorder {
        id: i32,
        game_ids: Vec<i32>,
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
    fn large_import_reply_preserves_games_and_partial_failures() {
        let summary = "x".repeat(4 * 1024 * 1024);
        let frame = Response::Ok {
            data: json!({
                "total":2, "success":1, "failed":1, "ids":[42],
                "games":[{"id":42, "sources":[{"source":"vndb","data":{"summary":summary}}],
                          "display":{"summary":summary}}],
                "errors":[{"index":1,"message":"导入失败"}]
            }),
        }
        .into_frame()
        .unwrap();
        let size = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
        assert_eq!(size, frame.len() - 4);
        assert!(size > 8 * 1024 * 1024);
        let Response::Ok { data } = Response::read_frame(&frame[..]).unwrap() else {
            panic!("超出请求上限的响应仍须保留写入结果");
        };
        assert_eq!(data["ids"], json!([42]));
        assert_eq!(data["games"][0]["sources"][0]["data"]["summary"], summary);
        assert_eq!(data["games"][0]["display"]["summary"], summary);
        assert_eq!(data["failed"], 1);
        assert_eq!(data["errors"][0], json!({"index":1,"message":"导入失败"}));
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
