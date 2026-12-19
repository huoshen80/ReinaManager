use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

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
}
