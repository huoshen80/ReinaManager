use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use reinacli::{GameListOptions, MAX_REQUEST_BYTES, Request};
use std::io::Read;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "reinacli",
    version,
    about = "ReinaManager 本地命令行客户端（按需启动无窗口后台，支持 --json）"
)]
pub struct Arguments {
    /// 连接开发版，默认连接正式版（含便携版）。
    #[arg(long, global = true)]
    pub dev: bool,
    /// 以 JSON 输出结果和错误，适合脚本和 Agent。
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 检查主程序连接和协议版本。
    Ping,
    /// 输出英文 Agent 指南，无需启动主程序。
    Guide,
    /// 查询游玩时长、分布和会话，支持手动补录和删除。
    Stats {
        #[command(subcommand)]
        command: Stats,
    },
    /// 扫描尚未导入的游戏目录，不执行导入。
    Scan {
        /// 目录路径，相对路径按当前终端所在目录解析。
        path: PathBuf,
        /// 最大扫描深度（2 至 5）。
        #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(2..=5))]
        max_depth: u8,
        /// 按可执行文件或一级子目录发现游戏。
        #[arg(long, default_value = "executable", value_parser = ["executable", "first_level_directory"])]
        scan_mode: String,
        /// 一级子目录模式下同时查找可执行文件。
        #[arg(long)]
        scan_executables: bool,
    },
    /// 只读扫描 Steam 启动项。
    Steam {
        /// 隐藏已导入游戏。
        #[arg(long)]
        exclude_existing: bool,
    },
    /// 查询游戏存档备份数量和记录。
    Savedata {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
    },
    /// 查询和修改本地游戏（不执行远端元数据搜索）。
    Games {
        #[command(subcommand)]
        command: Games,
    },
    /// 管理真实分组和分类。
    Collections {
        #[command(subcommand)]
        command: Collections,
    },
}

#[derive(clap::Args)]
struct SessionPage {
    /// 每页数量，最多 100。
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u64).range(1..=100))]
    limit: u64,
    /// 跳过的会话数量。
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u64).range(0..=1_000_000))]
    offset: u64,
}

#[derive(Subcommand)]
enum Stats {
    /// 查看全库累计时长和各游戏统计。
    Summary,
    /// 查看单个游戏的游玩统计。
    Game {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
    },
    /// 按时间倒序查看游戏会话。
    Sessions {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
        #[command(flatten)]
        page: SessionPage,
    },
    /// 查询全库最近会话。
    Recent {
        #[command(flatten)]
        page: SessionPage,
    },
    /// 按会话开始的本地小时和星期统计分钟数，含起止日。
    Distribution {
        #[arg(long, value_name = "YYYY-MM-DD")]
        start_date: String,
        #[arg(long, value_name = "YYYY-MM-DD")]
        end_date: String,
        /// 可重复指定游戏 ID，默认统计全库。
        #[arg(long = "game-id", value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    /// 补录指定游戏的一次游玩会话。
    AddSession {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
        /// 会话开始时间，Unix 秒级时间戳。
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        start_time: i32,
        /// 游玩时长，单位为分钟。
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        duration: i32,
    },
    /// 删除单条游玩会话，同时更新游戏统计。
    DeleteSession {
        /// 会话 ID，可通过 stats sessions 或 stats recent 查询。
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        session_id: i32,
    },
}

#[derive(Subcommand)]
enum Games {
    /// 列出指定来源的本地游戏 ID 和来源作品 ID。
    Bindings {
        /// 来源标识，例如 bgm、vndb 或 kun。
        source: String,
    },
    /// 按名称或别名查询，支持筛选排序，默认按游戏 ID 升序分页。
    List {
        #[arg(long)]
        query: Option<String>,
        /// 每页数量，0 表示全部；默认 20，分页时最多 100。
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(0..=100))]
        limit: u32,
        /// 输出全部匹配游戏，等同于 --limit 0。
        #[arg(long, conflicts_with_all = ["limit", "offset"])]
        all: bool,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=1_000_000))]
        offset: u32,
        /// 多选状态取 OR：wish、played、playing、on-hold、dropped。
        #[arg(long, value_parser = ["wish", "played", "playing", "on-hold", "dropped"], action = clap::ArgAction::Append)]
        status: Vec<String>,
        /// 可重复传入；多个标签必须全部满足（AND）。
        #[arg(long, action = clap::ArgAction::Append)]
        tag: Vec<String>,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..), conflicts_with = "group")]
        collection: Option<i32>,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        group: Option<i32>,
        #[arg(long = "type", value_parser = ["all", "local", "online", "iscustom"])]
        game_type: Option<String>,
        #[arg(long, value_parser = ["id", "addtime", "datetime", "lastplayed", "bgmrank", "vndbrank", "userratingrank", "namesort", "manual"])]
        sort: Option<String>,
        #[arg(long, value_parser = ["asc", "desc"])]
        order: Option<String>,
        /// 按现有成人内容判定筛选，true=成人，false=非成人。
        #[arg(long)]
        nsfw: Option<bool>,
    },
    /// 从 JSON 对象新增游戏，不执行在线元数据识别。
    Create {
        #[arg(long)]
        file: PathBuf,
    },
    /// 从 JSON 数组批量新增，逐项返回成功与失败结果。
    Import {
        #[arg(long)]
        file: PathBuf,
    },
    /// 删除游戏记录和关联封面，不删除游戏安装目录。
    Delete {
        #[arg(required = true, num_args = 1.., value_parser = clap::value_parser!(i32).range(1..))]
        ids: Vec<i32>,
    },
    /// 查看游戏所在的分类 ID。
    Collections {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    /// 完整替换游戏所属分类，空列表表示移出所有分类。
    SetCollections {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        collection_ids: Vec<i32>,
    },
    /// 读取游戏原始详情，包含本地路径，请勿公开输出。
    Get {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    /// 应用游戏更新 JSON；custom_data 按字段合并，未提供字段保留。
    Update {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum Collections {
    /// 读取分组或分类详情。
    Get {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    /// 更新 name、parent_id、icon；使用 JSON 字段补丁。
    Update {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(long)]
        file: PathBuf,
    },
    /// 删除分组或分类及其下属分类和成员关联，不删除游戏。
    Delete {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    /// 将分类移动到另一个根分组。
    Move {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        parent_id: i32,
    },
    /// 完整替换分类成员；空列表表示清空分类。
    SetGames {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    /// 按提供顺序保存分类内全部游戏的手动顺序，不改变成员。
    Reorder {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    /// 不传 parent-id 列出分组，传入分组 ID 列出其分类。
    List {
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        parent_id: Option<i32>,
        #[arg(long, value_parser = ["created_at", "updated_at", "game_count"])]
        sort: Option<String>,
        #[arg(long, value_parser = ["asc", "desc"], requires = "sort")]
        order: Option<String>,
    },
    /// 创建分组；传 parent-id 则在该分组中创建分类。
    Create {
        name: String,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        parent_id: Option<i32>,
    },
    /// 重命名分组或分类。
    Rename {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        name: String,
    },
    /// 列出分类中的游戏 ID。
    Games {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    /// 将游戏加入分类。
    Add {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(required = true, num_args = 1.., value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    /// 将游戏移出分类，不删除游戏。
    Remove {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(required = true, num_args = 1.., value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
}

impl Arguments {
    pub fn parse_cli(raw: Vec<std::ffi::OsString>) -> Result<Self, clap::Error> {
        let command = Self::command();
        let mut inventory = String::from("子命令一览");
        for group in command
            .get_subcommands()
            .filter(|group| group.has_subcommands())
        {
            let names = group
                .get_subcommands()
                .map(clap::Command::get_name)
                .collect::<Vec<_>>();
            inventory.push_str(&format!("\n  {}  {}", group.get_name(), names.join(", ")));
        }
        Self::from_arg_matches_mut(&mut command.after_help(inventory).try_get_matches_from(raw)?)
    }

    /// 指南只使用客户端内嵌内容，无需初始化应用目录或发送请求。
    pub fn request(self) -> Result<Option<Request>, String> {
        Ok(Some(match self.command {
            Command::Ping => Request::Ping,
            Command::Guide => return Ok(None),
            Command::Savedata { game_id } => Request::Savedata { game_id },
            Command::Steam { exclude_existing } => Request::Steam { exclude_existing },
            Command::Scan {
                path,
                max_depth,
                scan_mode,
                scan_executables,
            } => {
                let path = std::path::absolute(path)
                    .map_err(|error| format!("解析扫描目录失败: {error}"))?
                    .into_os_string()
                    .into_string()
                    .map_err(|_| "扫描路径必须为 UTF-8")?;
                Request::Scan {
                    path,
                    max_depth: max_depth.into(),
                    scan_executables: scan_executables || scan_mode == "executable",
                    scan_mode,
                }
            }
            Command::Stats { command } => match command {
                Stats::Summary => Request::StatsSummary,
                Stats::Game { game_id } => Request::StatsGame { game_id },
                Stats::Sessions { game_id, page } => Request::StatsSessions {
                    game_id,
                    limit: page.limit,
                    offset: page.offset,
                },
                Stats::Recent { page } => Request::StatsRecent {
                    limit: page.limit,
                    offset: page.offset,
                },
                Stats::Distribution {
                    game_ids,
                    start_date,
                    end_date,
                } => Request::StatsDistribution {
                    game_ids,
                    start_date,
                    end_date,
                },
                Stats::AddSession {
                    game_id,
                    start_time,
                    duration,
                } => Request::StatsAddSession {
                    game_id,
                    start_time,
                    duration,
                },
                Stats::DeleteSession { session_id } => Request::StatsDeleteSession { session_id },
            },
            Command::Games { command } => match command {
                Games::Bindings { source } => Request::GamesBindings { source },
                Games::List {
                    query,
                    limit,
                    offset,
                    all,
                    status,
                    tag,
                    collection,
                    group,
                    game_type,
                    sort,
                    order,
                    nsfw,
                } => {
                    if limit == 0 && offset != 0 {
                        return Err("输出全部游戏时不能指定非零 offset".into());
                    }
                    Request::GamesList {
                        query,
                        limit: if all { 0 } else { limit },
                        offset,
                        options: GameListOptions {
                            statuses: status
                                .iter()
                                .map(|s| match s.as_str() {
                                    "wish" => 1,
                                    "played" => 2,
                                    "playing" => 3,
                                    "on-hold" => 4,
                                    "dropped" => 5,
                                    _ => unreachable!(),
                                })
                                .collect(),
                            tags: tag,
                            collection_id: collection,
                            group_id: group,
                            game_type,
                            sort,
                            order,
                            nsfw,
                        },
                    }
                }
                Games::Get { id } => Request::GameGet { id },
                Games::Create { file } => Request::GameCreate {
                    game: read_json(file)?,
                },
                Games::Import { file } => Request::GamesImport {
                    games: read_json(file)?,
                },
                Games::Delete { ids } => Request::GamesDelete { ids },
                Games::Collections { id } => Request::GameCollections { id },
                Games::SetCollections { id, collection_ids } => {
                    Request::GameSetCollections { id, collection_ids }
                }
                Games::Update { id, file } => Request::GameUpdate {
                    id,
                    updates: read_json(file)?,
                },
            },
            Command::Collections { command } => match command {
                Collections::Get { id } => Request::CollectionGet { id },
                Collections::Update { id, file } => Request::CollectionUpdate {
                    id,
                    updates: read_json(file)?,
                },
                Collections::Move { id, parent_id } => Request::CollectionUpdate {
                    id,
                    updates: serde_json::json!({"parent_id": parent_id}),
                },
                Collections::Delete { id } => Request::CollectionDelete { id },
                Collections::SetGames { id, game_ids } => {
                    Request::CollectionSetGames { id, game_ids }
                }
                Collections::Reorder { id, game_ids } => {
                    Request::CollectionReorder { id, game_ids }
                }
                Collections::List {
                    parent_id,
                    sort,
                    order,
                } => Request::CollectionsList {
                    parent_id,
                    order: sort.as_ref().map(|_| order.unwrap_or_else(|| "asc".into())),
                    sort,
                },
                Collections::Create { name, parent_id } => {
                    Request::CollectionCreate { name, parent_id }
                }
                Collections::Rename { id, name } => Request::CollectionRename { id, name },
                Collections::Games { id } => Request::CollectionGames { id },
                Collections::Add { id, game_ids } => Request::CollectionAdd { id, game_ids },
                Collections::Remove { id, game_ids } => Request::CollectionRemove { id, game_ids },
            },
        }))
    }
}

fn read_json(path: PathBuf) -> Result<serde_json::Value, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("无法打开输入文件: {e}"))?;
    let mut bytes = Vec::new();
    file.take((MAX_REQUEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("无法读取输入文件: {e}"))?;
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err("输入文件超过 64 KiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("输入文件不是有效 JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(args: &[&str]) -> Request {
        Arguments::parse_cli(args.iter().map(Into::into).collect())
            .unwrap()
            .request()
            .unwrap()
            .expect("应生成服务端请求")
    }

    #[test]
    fn guide_is_local_and_scans_resolve_relative_paths_in_the_client() {
        let guide = Arguments::try_parse_from(["reinacli", "guide", "--json"]).unwrap();
        assert!(guide.request().unwrap().is_none());
        let scan = request(&["reinacli", "scan", "games"]);
        assert!(!scan.is_mutation());
        assert!(
            matches!(scan, Request::Scan { path, scan_executables: true, .. } if std::path::Path::new(&path) == std::env::current_dir().unwrap().join("games"))
        );
    }

    #[test]
    fn session_writes_trigger_refresh_and_keep_seconds_and_minutes_distinct() {
        let add = request(&[
            "reinacli",
            "stats",
            "add-session",
            "42",
            "--start-time",
            "1700000000",
            "--duration",
            "25",
        ]);
        assert!(add.is_mutation());
        assert!(matches!(
            add,
            Request::StatsAddSession {
                game_id: 42,
                start_time: 1700000000,
                duration: 25
            }
        ));
        assert!(request(&["reinacli", "stats", "delete-session", "11"]).is_mutation());
        let range = request(&[
            "reinacli",
            "stats",
            "distribution",
            "--game-id",
            "3",
            "--game-id",
            "5",
            "--start-date",
            "2026-01-01",
            "--end-date",
            "2026-01-31",
        ]);
        assert!(!range.is_mutation());
        assert!(matches!(range, Request::StatsDistribution { game_ids, .. } if game_ids == [3, 5]));
    }

    #[test]
    fn existing_filters_and_empty_membership_commands_map_to_explicit_requests() {
        let filters = Arguments::try_parse_from([
            "reinacli",
            "games",
            "list",
            "--status",
            "playing",
            "--status",
            "played",
            "--tag",
            "剧情",
            "--tag",
            "悬疑",
            "--collection",
            "9",
            "--sort",
            "manual",
        ])
        .unwrap()
        .request()
        .unwrap();
        let Some(Request::GamesList { options, .. }) = filters else {
            panic!("应为游戏列表请求")
        };
        assert_eq!(options.statuses, vec![3, 2]);
        assert_eq!(options.tags, vec!["剧情", "悬疑"]);
        assert_eq!(options.collection_id, Some(9));
        assert!(
            matches!(request(&["reinacli", "collections", "set-games", "9"]), Request::CollectionSetGames { game_ids, .. } if game_ids.is_empty())
        );
        assert!(
            matches!(request(&["reinacli", "games", "set-collections", "7"]), Request::GameSetCollections { collection_ids, .. } if collection_ids.is_empty())
        );
        assert!(Arguments::try_parse_from(["reinacli", "games", "delete"]).is_err());
        assert!(
            matches!(request(&["reinacli", "collections", "list", "--sort", "game_count"]), Request::CollectionsList { sort: Some(_), order: Some(order), .. } if order == "asc")
        );
    }

    #[test]
    fn all_and_zero_limit_disable_pagination_without_mixing_offsets() {
        for args in [
            vec!["reinacli", "games", "list", "--all"],
            vec!["reinacli", "games", "list", "--limit", "0"],
        ] {
            assert!(matches!(
                request(&args),
                Request::GamesList {
                    limit: 0,
                    offset: 0,
                    ..
                }
            ));
        }
        assert!(
            Arguments::try_parse_from(["reinacli", "games", "list", "--all", "--limit", "20"])
                .is_err()
        );
        assert!(
            Arguments::try_parse_from([
                "reinacli", "games", "list", "--limit", "0", "--offset", "1"
            ])
            .unwrap()
            .request()
            .is_err()
        );
        assert!(matches!(
            request(&["reinacli", "games", "list"]),
            Request::GamesList { limit: 20, .. }
        ));
    }

    #[test]
    fn json_is_global_and_does_not_change_the_business_request() {
        for args in [
            vec!["reinacli", "--json", "games", "get", "7"],
            vec!["reinacli", "games", "get", "7", "--json"],
        ] {
            let arguments = Arguments::try_parse_from(args).unwrap();
            assert!(arguments.json);
            assert!(matches!(
                arguments.request().unwrap(),
                Some(Request::GameGet { id: 7 })
            ));
        }
        assert!(
            !Arguments::try_parse_from(["reinacli", "ping"])
                .unwrap()
                .json
        );
    }
}
