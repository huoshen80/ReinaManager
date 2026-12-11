use clap::{ArgGroup, CommandFactory, FromArgMatches, Parser, Subcommand};
use reinacli::{GameListOptions, MAX_REQUEST_BYTES, MetadataOperation, Request};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Read;
use std::path::PathBuf;

const SEARCH_SOURCES: [&str; 8] = [
    "mixed",
    "bgm",
    "vndb",
    "hikarinagi",
    "ymgal",
    "kun",
    "dlsite",
    "erogamescape",
];
const DEFAULT_SOURCE: &str = "mixed";
const DEFAULT_SEARCH_LIMIT: u32 = 10;

#[derive(Parser)]
#[command(
    name = "reinacli",
    version,
    about = "ReinaManager 本地命令行客户端（按需启动无窗口后台，支持 --json）"
)]
pub struct Arguments {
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
    /// 只读搜索在线候选，或按来源 ID 预览可匹配的作品详情。
    #[command(
        group(ArgGroup::new("lookup").args(["query", "external_id"]).required(true)),
        after_long_help = "示例\n  reinacli search \"<作品名称>\" --source vndb\n  reinacli search --source vndb --id <来源作品ID> --json"
    )]
    Search {
        /// 作品名称或关键词。
        #[arg(value_name = "NAME")]
        query: Option<String>,
        /// 数据源。按名称搜索默认使用应用设置中的 Mixed。
        #[arg(long, value_parser = SEARCH_SOURCES)]
        source: Option<String>,
        /// 来源作品 ID，需同时指定单一来源。
        #[arg(long = "id", value_name = "EXTERNAL_ID", requires = "source")]
        external_id: Option<String>,
        /// 名称搜索时每个来源的最大候选数，默认 10。
        #[arg(long, conflicts_with = "external_id", value_parser = clap::value_parser!(u32).range(1..=20))]
        limit: Option<u32>,
    },
    /// 输出面向 Agent 的英文使用指南，无需连接主程序。
    Guide,
    /// 搜索、预览和匹配远端游戏元数据。
    Metadata {
        #[command(subcommand)]
        command: Metadata,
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

#[derive(Subcommand)]
enum Metadata {
    /// 按名称搜索候选，默认查询设置中启用的 Mixed 来源。
    Search {
        /// 作品名称或关键词。
        query: String,
        /// 数据源：mixed、bgm、vndb、hikarinagi、ymgal、kun、dlsite、erogamescape。
        #[arg(long, default_value = DEFAULT_SOURCE)]
        source: String,
        /// 每个来源的最大候选数。
        #[arg(long, default_value_t = DEFAULT_SEARCH_LIMIT, value_parser = clap::value_parser!(u32).range(1..=20))]
        limit: u32,
    },
    /// 按明确的来源作品 ID 预览元数据。
    Get {
        /// 单一在线数据源。
        #[arg(long)]
        source: String,
        /// 来源作品 ID。
        #[arg(long = "id")]
        external_id: String,
    },
    /// 将明确选定的来源作品写入本地游戏，并将该来源用于显示。
    Match {
        /// 本地库中已有的游戏 ID。
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
        /// 单一在线数据源。
        #[arg(long)]
        source: String,
        /// 来源作品 ID，可先用 search --id 预览。
        #[arg(long = "id")]
        external_id: String,
    },
}

#[derive(Subcommand)]
enum Games {
    /// 按名称或别名查询，支持筛选排序，默认按游戏 ID 升序分页。
    List {
        /// 本地游戏名称或别名。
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
        /// 按分类 ID 限定结果。
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..), conflicts_with = "group")]
        collection: Option<i32>,
        /// 按根分组 ID 限定结果。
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
        /// 包含单个游戏对象的 UTF-8 JSON 文件。
        #[arg(long)]
        file: PathBuf,
    },
    /// 从 JSON 数组批量新增，逐项返回成功与失败结果。
    Import {
        /// 包含游戏对象数组的 UTF-8 JSON 文件。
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
        /// 本地游戏 ID。
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        /// 包含待修改字段的 UTF-8 JSON 文件。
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
        /// 分组或分类 ID。
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        /// 包含待修改字段的 UTF-8 JSON 文件。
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
    pub fn parse_cli(raw: impl IntoIterator<Item = OsString>) -> Result<Self, clap::Error> {
        let command = Self::command();
        let mut inventory = String::from("子命令一览");
        for group in command
            .get_subcommands()
            .filter(|command| command.has_subcommands())
        {
            let names = group
                .get_subcommands()
                .map(clap::Command::get_name)
                .collect::<Vec<_>>();
            write!(inventory, "\n  {}  {}", group.get_name(), names.join(", "))
                .expect("字符串写入不会失败");
        }
        let mut command = command.after_help(inventory);
        let parsed = Self::from_arg_matches_mut(&mut command.try_get_matches_from_mut(raw)?)?;
        if let Command::Search {
            source: Some(source),
            external_id: Some(_),
            ..
        } = &parsed.command
            && source == DEFAULT_SOURCE
        {
            return Err(command.error(
                clap::error::ErrorKind::ArgumentConflict,
                "按 ID 预览时需要指定单一来源",
            ));
        }
        Ok(parsed)
    }

    pub fn request(self) -> Result<Option<Request>, String> {
        let request = match self.command {
            Command::Ping => Request::Ping,
            Command::Guide => return Ok(None),
            Command::Search {
                query,
                source,
                external_id,
                limit,
            } => Request::Metadata {
                operation: match external_id {
                    Some(external_id) => MetadataOperation::Get {
                        source: source.expect("按 ID 预览要求指定来源"),
                        external_id,
                    },
                    None => MetadataOperation::Search {
                        query: query.expect("名称搜索要求关键词"),
                        source: source.unwrap_or_else(|| DEFAULT_SOURCE.into()),
                        limit: limit.unwrap_or(DEFAULT_SEARCH_LIMIT),
                    },
                },
            },
            Command::Metadata { command } => Request::Metadata {
                operation: match command {
                    Metadata::Search {
                        query,
                        source,
                        limit,
                    } => MetadataOperation::Search {
                        query,
                        source,
                        limit,
                    },
                    Metadata::Get {
                        source,
                        external_id,
                    } => MetadataOperation::Get {
                        source,
                        external_id,
                    },
                    Metadata::Match {
                        game_id,
                        source,
                        external_id,
                    } => MetadataOperation::Match {
                        game_id,
                        source,
                        external_id,
                    },
                },
            },
            Command::Games { command } => match command {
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
        };
        Ok(Some(request))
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
    use clap::error::ErrorKind;

    fn parse(args: &[&str]) -> Result<Arguments, clap::Error> {
        Arguments::parse_cli(
            std::iter::once("reinacli")
                .chain(args.iter().copied())
                .map(OsString::from),
        )
    }

    #[test]
    fn standalone_search_uses_only_read_only_metadata_operations() {
        let name = parse(&["search", "CLANNAD"])
            .unwrap()
            .request()
            .unwrap()
            .unwrap();
        assert!(!name.is_mutation());
        assert!(
            matches!(name, Request::Metadata { operation: MetadataOperation::Search { query, source, limit: 10 } } if query == "CLANNAD" && source == "mixed")
        );
        let id = parse(&["search", "--source", "vndb", "--id", "v4"])
            .unwrap()
            .request()
            .unwrap()
            .unwrap();
        assert!(!id.is_mutation());
        assert!(
            matches!(id, Request::Metadata { operation: MetadataOperation::Get { source, external_id } } if source == "vndb" && external_id == "v4")
        );
        for invalid in [
            &["search"][..],
            &["search", "--id", "v4"],
            &["search", "--source", "mixed", "--id", "v4"],
            &["search", "--source", "vndb", "--id", "v4", "CLANNAD"],
            &["search", "--source", "vndb", "--id", "v4", "--limit", "3"],
        ] {
            assert!(parse(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn help_catalog_covers_every_supported_command_and_subcommand() {
        let root = parse(&["help"]).err().unwrap();
        assert_eq!(root.kind(), ErrorKind::DisplayHelp);
        let root = root.to_string();
        assert!(!root.contains("--dev"));
        let (_, inventory) = root.split_once("子命令一览").unwrap();
        for group in Arguments::command().get_subcommands() {
            let group_name = group.get_name();
            assert!(root.contains(group_name));
            let help = parse(&["help", group_name]).err().unwrap();
            assert_eq!(help.kind(), ErrorKind::DisplayHelp);
            for leaf in group.get_subcommands() {
                let name = leaf.get_name();
                let catalog = inventory
                    .lines()
                    .find(|line| line.trim_start().starts_with(&format!("{group_name}  ")))
                    .unwrap();
                assert!(
                    catalog
                        .split(|c: char| c == ',' || c.is_ascii_whitespace())
                        .any(|part| part == name)
                );
                for args in [["help", group_name, name], [group_name, name, "--help"]] {
                    let help = parse(&args).err().unwrap();
                    assert_eq!(help.kind(), ErrorKind::DisplayHelp);
                    assert!(
                        help.to_string()
                            .contains(&format!("reinacli {group_name} {name}"))
                    );
                }
            }
        }
        assert_eq!(
            parse(&["help", "help"]).err().unwrap().kind(),
            ErrorKind::DisplayHelp
        );
        assert!(parse(&["guide"]).unwrap().request().unwrap().is_none());
    }

    #[test]
    fn runtime_environment_is_not_a_cli_option() {
        assert_eq!(
            parse(&["--dev", "ping"]).err().unwrap().kind(),
            ErrorKind::UnknownArgument
        );
        assert_eq!(
            parse(&["ping", "--dev"]).err().unwrap().kind(),
            ErrorKind::UnknownArgument
        );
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
        .unwrap()
        .unwrap();
        let Request::GamesList { options, .. } = filters else {
            panic!("应为游戏列表请求")
        };
        assert_eq!(options.statuses, vec![3, 2]);
        assert_eq!(options.tags, vec!["剧情", "悬疑"]);
        assert_eq!(options.collection_id, Some(9));
        assert!(
            matches!(Arguments::try_parse_from(["reinacli", "collections", "set-games", "9"]).unwrap().request().unwrap().unwrap(), Request::CollectionSetGames { game_ids, .. } if game_ids.is_empty())
        );
        assert!(
            matches!(Arguments::try_parse_from(["reinacli", "games", "set-collections", "7"]).unwrap().request().unwrap().unwrap(), Request::GameSetCollections { collection_ids, .. } if collection_ids.is_empty())
        );
        assert!(Arguments::try_parse_from(["reinacli", "games", "delete"]).is_err());
        assert!(
            matches!(Arguments::try_parse_from(["reinacli", "collections", "list", "--sort", "game_count"]).unwrap().request().unwrap().unwrap(), Request::CollectionsList { sort: Some(_), order: Some(order), .. } if order == "asc")
        );
    }

    #[test]
    fn all_and_zero_limit_disable_pagination_without_mixing_offsets() {
        for args in [
            vec!["reinacli", "games", "list", "--all"],
            vec!["reinacli", "games", "list", "--limit", "0"],
        ] {
            let request = Arguments::try_parse_from(args)
                .unwrap()
                .request()
                .unwrap()
                .unwrap();
            assert!(matches!(
                request,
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
            Arguments::try_parse_from(["reinacli", "games", "list"])
                .unwrap()
                .request()
                .unwrap()
                .unwrap(),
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
                arguments.request().unwrap().unwrap(),
                Request::GameGet { id: 7 }
            ));
        }
        assert!(
            !Arguments::try_parse_from(["reinacli", "ping"])
                .unwrap()
                .json
        );
    }
}
