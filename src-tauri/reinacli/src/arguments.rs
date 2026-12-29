use clap::{ArgGroup, CommandFactory, FromArgMatches, Parser, Subcommand};
use reinacli::{GameListOptions, MAX_REQUEST_BYTES, MetadataOperation, Request};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Read;
use std::path::PathBuf;

pub(crate) const SEARCH_SOURCES: [&str; 8] = [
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

#[derive(clap::Args)]
struct ScrapeOptions {
    #[arg(help = "Language for this lookup only, where supported by the provider", long, global = true, value_parser = ["zh-CN", "zh-TW", "en-US", "ja-JP"])]
    language: Option<String>,
    #[arg(help = "Tag spoiler level for this lookup only (0-2)", long, global = true, value_parser = clap::value_parser!(u8).range(0..=2))]
    spoiler_level: Option<u8>,
}

#[derive(clap::Args)]
struct SearchOptions {
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..),
        help = "Try a Steam store AppID first on Hikarinagi and Kun. Keep all Steam candidates even with --limit")]
    steam_app_id: Option<u32>,
    #[arg(help = "Search 2 to 4 distinct providers together, e.g. bgm,vndb")]
    #[arg(long, value_delimiter = ',', conflicts_with = "source",
        value_parser = clap::builder::PossibleValuesParser::new(SEARCH_SOURCES.into_iter().skip(1)))]
    sources: Vec<String>,
}

#[derive(Parser)]
#[command(
    name = "reinacli",
    version,
    about = "Manage your ReinaManager library. Starts a headless instance when needed."
)]
pub struct Arguments {
    #[arg(
        help = "Use the development library instead of the production library (including portable installs)",
        long,
        global = true
    )]
    pub dev: bool,
    #[arg(
        help = "Print results and errors as JSON for scripts and agents",
        long,
        global = true
    )]
    pub json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Check the connection and protocol version")]
    Ping,
    #[command(about = "Check or quit the current instance without starting it")]
    App {
        #[command(subcommand)]
        command: App,
    },
    #[command(about = "Back up or restore the game library")]
    Database {
        #[command(subcommand)]
        command: Database,
    },
    #[command(about = "Search online by title or preview a game by provider ID",
        group(ArgGroup::new("lookup").args(["query", "external_id"]).required(true)),
        after_long_help = "Examples\n  reinacli search \"CLANNAD\" --source vndb\n  reinacli search --source vndb --id v4 --json"
    )]
    Search {
        #[command(flatten)]
        options: ScrapeOptions,
        #[command(flatten)]
        mixed: SearchOptions,
        #[arg(help = "Game title or keyword", value_name = "NAME")]
        query: Option<String>,
        #[arg(help = "Provider to search (defaults to the configured Mixed providers)", long, value_parser = SEARCH_SOURCES)]
        source: Option<String>,
        #[arg(
            help = "External game ID. Requires a single provider via --source",
            long = "id",
            value_name = "EXTERNAL_ID",
            conflicts_with = "steam_app_id",
            requires = "source"
        )]
        external_id: Option<String>,
        #[arg(help = "Maximum results per provider for title searches (default 10)", long, conflicts_with = "external_id", value_parser = clap::value_parser!(u32).range(1..=20))]
        limit: Option<u32>,
    },
    #[command(
        about = "Read the offline agent guide and workflows",
        after_help = "Examples\n  reinacli guide games\n  reinacli guide --all --json"
    )]
    Guide {
        #[arg(
            help = "Read one topic. Omit for an overview and common rules",
            value_enum
        )]
        topic: Option<crate::guide::Topic>,
        #[arg(help = "Print the complete manual", long, conflicts_with = "topic")]
        all: bool,
    },
    #[command(about = "Find online metadata and fetch drafts for games update")]
    Metadata {
        #[command(flatten)]
        options: ScrapeOptions,
        #[command(subcommand)]
        command: Metadata,
    },

    #[command(about = "Analyze playtime and manage recorded sessions")]
    Stats {
        #[command(subcommand)]
        command: Stats,
    },
    #[command(about = "Find games in a directory without importing them")]
    Scan {
        #[arg(help = "Directory to scan. Relative paths start at the current working directory")]
        path: PathBuf,
        #[arg(help = "Maximum scan depth (2-5)", long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(2..=5))]
        max_depth: u8,
        #[arg(help = "Find games by executable or by top-level directory", long, default_value = "executable", value_parser = ["executable", "first_level_directory"])]
        scan_mode: String,
        #[arg(help = "Also look for executables in top-level directory mode", long)]
        scan_executables: bool,
    },
    #[command(about = "List Steam launch targets without importing them")]
    Steam {
        #[arg(
            long,
            value_name = "FILE",
            conflicts_with = "exclude_existing",
            help = "Resolve one .url or .desktop shortcut against the local Steam library"
        )]
        shortcut: Option<PathBuf>,
        #[arg(help = "Hide games already in the library", long)]
        exclude_existing: bool,
    },
    #[command(about = "List save backups and their count for a game")]
    Savedata {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
    },
    #[command(about = "Query and edit local games without searching online")]
    Games {
        #[command(subcommand)]
        command: Games,
    },
    #[command(about = "Manage library groups, categories and membership")]
    Collections {
        #[command(subcommand)]
        command: Collections,
    },
}

#[derive(clap::Args)]
struct SessionPage {
    #[arg(help = "Sessions per page (up to 100)", long, default_value_t = 20, value_parser = clap::value_parser!(u64).range(1..=100))]
    limit: u64,
    #[arg(help = "Number of sessions to skip", long, default_value_t = 0, value_parser = clap::value_parser!(u64).range(0..=1_000_000))]
    offset: u64,
}

#[derive(Subcommand)]
enum Stats {
    #[command(about = "Show total playtime and per-game statistics")]
    Summary,
    #[command(about = "Show playtime statistics for one game")]
    Game {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
    },
    #[command(about = "List sessions for one game, newest first")]
    Sessions {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
        #[command(flatten)]
        page: SessionPage,
    },
    #[command(about = "List recent sessions across the library")]
    Recent {
        #[command(flatten)]
        page: SessionPage,
    },
    #[command(about = "Group minutes by local start hour and weekday, including both dates")]
    Distribution {
        #[arg(long, value_name = "YYYY-MM-DD")]
        start_date: String,
        #[arg(long, value_name = "YYYY-MM-DD")]
        end_date: String,
        #[arg(help = "Limit results to these games. Repeat for multiple IDs or omit for the entire library", long = "game-id", value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    #[command(about = "Record a play session for a game")]
    AddSession {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_id: i32,
        #[arg(help = "Session start time in Unix seconds", long, value_parser = clap::value_parser!(i32).range(1..))]
        start_time: i32,
        #[arg(help = "Session duration in minutes", long, value_parser = clap::value_parser!(i32).range(1..))]
        duration: i32,
    },
    #[command(about = "Delete one session and update playtime statistics")]
    DeleteSession {
        #[arg(help = "Session ID from stats sessions or stats recent", value_parser = clap::value_parser!(i32).range(1..))]
        session_id: i32,
    },
}

#[derive(Subcommand)]
enum App {
    #[command(about = "Show app, window and background task status")]
    Status,
    #[command(about = "Quit the entire app unless a game or installation is running")]
    Quit,
}

#[derive(Subcommand)]
enum Database {
    #[command(about = "Back up the database and custom covers and return the archive path")]
    Backup,
    #[command(
        about = "Replace the library from a 7z or db file. Requires an idle headless instance"
    )]
    Restore {
        path: PathBuf,
        #[arg(
            help = "Confirm replacement. Restore stops if the protective backup fails",
            long,
            required = true
        )]
        confirm: bool,
    },
}

#[derive(Subcommand)]
enum Games {
    #[command(about = "Launch a game and track playtime")]
    Launch {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(
            help = "Track elapsed time from launch to exit instead of active time",
            long
        )]
        elapsed: bool,
    },
    #[command(about = "Terminate a tracked game. Unsaved progress may be lost")]
    Stop {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    #[command(about = "List games tracked by this instance")]
    Running,
    #[command(about = "List local game IDs and their external IDs for one provider")]
    Bindings {
        #[arg(help = "Provider key, e.g. bgm, vndb or kun")]
        source: String,
    },
    #[command(
        about = "Find games by title or alias. Defaults to ascending game ID",
        after_help = "Example\n  reinacli games list --status playing --tag Story --sort lastplayed --order desc --json"
    )]
    List {
        #[arg(help = "Match names, aliases and titles in other languages", long)]
        query: Option<String>,
        #[arg(help = "Games per page (1-100). Use 0 for all matches", long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(0..=100))]
        limit: u32,
        #[arg(help = "Return all matches, equivalent to --limit 0", long, conflicts_with_all = ["limit", "offset"])]
        all: bool,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=1_000_000))]
        offset: u32,
        #[arg(help = "Match any of the specified statuses. Repeat to include more", long, value_parser = ["wish", "played", "playing", "on-hold", "dropped"], action = clap::ArgAction::Append)]
        status: Vec<String>,
        #[arg(help = "Require every specified tag. Repeat to combine tags", long, action = clap::ArgAction::Append)]
        tag: Vec<String>,
        #[arg(help = "Category ID. Supports --sort manual", long, value_parser = clap::value_parser!(i32).range(1..), conflicts_with = "group")]
        collection: Option<i32>,
        #[arg(help = "Root group ID. Includes games in its categories", long, value_parser = clap::value_parser!(i32).range(1..))]
        group: Option<i32>,
        #[arg(long = "type", value_parser = ["all", "local", "online", "iscustom"])]
        game_type: Option<String>,
        #[arg(long, value_parser = ["id", "addtime", "datetime", "lastplayed", "bgmrank", "vndbrank", "userratingrank", "namesort", "manual"])]
        sort: Option<String>,
        #[arg(long, value_parser = ["asc", "desc"])]
        order: Option<String>,
        #[arg(help = "Use true for adult content or false to exclude it", long)]
        nsfw: Option<bool>,
    },
    #[command(
        about = "Add one game from a JSON object without an online lookup",
        after_help = "Example\n  reinacli games create --file game.json\n  {\"custom_data\":{\"name\":\"Game title\"}}\nSee reinacli guide games"
    )]
    Create {
        #[arg(help = "UTF-8 JSON object. Use - to read from stdin", long)]
        file: PathBuf,
    },
    #[command(
        about = "Import a JSON array and report successes and failures",
        after_help = "Example\n  reinacli games import --file games.json --json\n  [{\"custom_data\":{\"name\":\"Game title\"}}]\nSee reinacli guide import"
    )]
    Import {
        #[arg(
            help = "UTF-8 JSON array of 1 to 100 games. Use - to read from stdin",
            long
        )]
        file: PathBuf,
    },
    #[command(about = "Delete game records and associated covers. Keep installation directories")]
    Delete {
        #[arg(required = true, num_args = 1.., value_parser = clap::value_parser!(i32).range(1..))]
        ids: Vec<i32>,
    },
    #[command(about = "List the category IDs for a game")]
    Collections {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    #[command(about = "Replace all categories for a game. Omit category IDs to clear membership")]
    SetCollections {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        collection_ids: Vec<i32>,
    },
    #[command(about = "Read full game details. Keep local paths private")]
    Get {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    #[command(
        about = "Apply a game patch or a JSON draft from metadata get",
        after_help = "Example\n  reinacli games update 123 --file patch.json\n  {\"clear\":3,\"custom_data\":{\"user_rating\":8}}\nSee reinacli guide games and reinacli guide metadata"
    )]
    Update {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(help = "UTF-8 JSON object. Use - to read from stdin", long)]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum Collections {
    #[command(about = "Show details for a group or category")]
    Get {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    #[command(
        about = "Update name, parent_id or icon using a JSON patch",
        after_help = "Example\n  reinacli collections update 9 --file patch.json\n  {\"name\":\"Next up\",\"icon\":null}\nSee reinacli guide collections"
    )]
    Update {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(help = "UTF-8 JSON object. Use - to read from stdin", long)]
        file: PathBuf,
    },
    #[command(
        about = "Delete a group or category, its subcategories and membership links. Keep games"
    )]
    Delete {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    #[command(about = "Move a category to another root group")]
    Move {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        parent_id: i32,
    },
    #[command(about = "Replace all games in a category. Omit game IDs to clear it")]
    SetGames {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    #[command(about = "Save the order of all games in a category without changing membership")]
    Reorder {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    #[command(about = "List root groups or use --parent-id to list their categories")]
    List {
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        parent_id: Option<i32>,
        #[arg(long, value_parser = ["created_at", "updated_at", "game_count"])]
        sort: Option<String>,
        #[arg(long, value_parser = ["asc", "desc"], requires = "sort")]
        order: Option<String>,
    },
    #[command(about = "Create a group or use --parent-id to create a category in a group")]
    Create {
        name: String,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        parent_id: Option<i32>,
    },
    #[command(about = "Rename a group or category")]
    Rename {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        name: String,
    },
    #[command(about = "List game IDs in a category")]
    Games {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    #[command(about = "Add games to a category")]
    Add {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(required = true, num_args = 1.., value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    #[command(about = "Remove games from a category without deleting them")]
    Remove {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(required = true, num_args = 1.., value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
}

#[derive(Subcommand)]
enum Metadata {
    #[command(
        about = "Look up Hikarinagi and Kun work IDs by Bangumi or VNDB ID without changing the library",
        after_help = "Examples\n  reinacli metadata lookup --source bgm --id 3154 --json\n  reinacli metadata lookup --source vndb --id v2002 --json"
    )]
    Lookup {
        #[arg(long, value_parser = ["bgm", "vndb"])]
        source: String,
        #[arg(
            long = "id",
            help = "Bangumi subject ID or VNDB work ID, e.g. 3154 or v2002"
        )]
        external_id: String,
    },
    #[command(
        about = "Compose create JSON or an update patch offline from saved search results and details",
        after_help = "Example\n  reinacli metadata compose --file hits.json --pick bgm:13 --pick vndb:v4\nSee reinacli guide metadata. No network calls or writes."
    )]
    Compose {
        #[arg(
            long,
            required = true,
            help = "Raw search or metadata get JSON. Repeat for more files or use - for stdin"
        )]
        file: Vec<PathBuf>,
        #[arg(
            long,
            required = true,
            value_name = "SOURCE:ID",
            help = "Select one exact ID per provider. Repeat to combine providers"
        )]
        pick: Vec<String>,
        #[arg(
            long,
            help = "Emit upsert_sources for games update, preserving the display mode"
        )]
        update: bool,
        #[arg(
            long,
            help = "Use Mixed display with at least two sources (automatic on create)"
        )]
        mixed: bool,
    },
    #[command(about = "Search by title using the configured Mixed providers by default")]
    Search {
        #[command(flatten)]
        mixed: SearchOptions,
        #[arg(help = "Game title or keyword")]
        query: String,
        #[arg(help = "Provider to search", long, default_value = DEFAULT_SOURCE, value_parser=SEARCH_SOURCES)]
        source: String,
        #[arg(help = "Maximum results per provider", long, default_value_t = DEFAULT_SEARCH_LIMIT, value_parser = clap::value_parser!(u32).range(1..=20))]
        limit: u32,
    },
    #[command(
        about = "Preview one work by ID or fetch several provider IDs in parallel",
        after_help = "Examples\n  reinacli metadata get --source kun --id 86 --expand --json\n  reinacli metadata get --pick bgm:13 --pick vndb:v4 --json\nUse metadata compose before writing expanded or multi-ID results."
    )]
    Get {
        #[arg(help = "A single online provider", long, required_unless_present="pick", value_parser=clap::builder::PossibleValuesParser::new(SEARCH_SOURCES.into_iter().skip(1)))]
        source: Option<String>,
        #[arg(
            help = "External game ID",
            long = "id",
            required_unless_present = "pick"
        )]
        external_id: Option<String>,
        #[arg(long, conflicts_with_all=["source","external_id","expand"], value_name="SOURCE:ID", help="Fetch only the specified IDs. Repeat once per provider")]
        pick: Vec<String>,
        #[arg(
            long,
            help = "Also fetch linked details once using the enabled Mixed providers"
        )]
        expand: bool,
    },
}

pub enum Action {
    Local(String),
    Request(Request),
}

impl Arguments {
    pub fn parse_cli(raw: impl IntoIterator<Item = OsString>) -> Result<Self, clap::Error> {
        let command = Self::command();
        let mut inventory = String::from("Subcommands");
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
        inventory.push_str("\n\nFor agents: run 'reinacli guide' for topics or 'reinacli guide --all' for the full manual. Use --json for scripts.");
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
        if let Command::Search { mixed, .. }
        | Command::Metadata {
            command: Metadata::Search { mixed, .. },
            ..
        } = &parsed.command
        {
            let sources = &mixed.sources;
            if !sources.is_empty()
                && (!(2..=4).contains(&sources.len())
                    || sources
                        .iter()
                        .enumerate()
                        .any(|(i, s)| sources[..i].contains(s)))
            {
                return Err(command.error(
                    clap::error::ErrorKind::ValueValidation,
                    "--sources 须指定 2 至 4 个不同来源，单源搜索请用 --source",
                ));
            }
        }
        Ok(parsed)
    }

    /// 本地操作不初始化应用目录，也不发送请求。
    pub fn into_action(self) -> Result<Action, String> {
        Ok(Action::Request(match self.command {
            Command::Ping => Request::Ping,
            Command::App { command } => match command {
                App::Status => Request::AppStatus,
                App::Quit => Request::AppQuit,
            },
            Command::Database { command } => match command {
                Database::Backup => Request::DatabaseBackup,
                Database::Restore { path, confirm } => Request::DatabaseRestore {
                    path: std::path::absolute(path)
                        .map_err(|e| format!("无法解析备份路径: {e}"))?,
                    confirm,
                },
            },
            Command::Guide { topic, all } => {
                return Ok(Action::Local(crate::guide::render(topic, all, self.json)));
            }
            Command::Search {
                options,
                mixed,
                query,
                source,
                external_id,
                limit,
            } => Request::Metadata {
                language: options.language,
                spoiler_level: options.spoiler_level,
                operation: match external_id {
                    Some(external_id) => MetadataOperation::Get {
                        source: source.expect("按 ID 预览要求指定来源"),
                        external_id,
                    },
                    None => MetadataOperation::Search {
                        steam_app_id: mixed.steam_app_id,
                        sources: mixed.sources,
                        query: query.expect("名称搜索要求关键词"),
                        source: source.unwrap_or_else(|| DEFAULT_SOURCE.into()),
                        limit: limit.unwrap_or(DEFAULT_SEARCH_LIMIT),
                    },
                },
            },
            Command::Metadata { command, options } => Request::Metadata {
                operation: match command {
                    Metadata::Lookup {
                        source,
                        external_id,
                    } => MetadataOperation::Lookup {
                        source,
                        external_id,
                    },
                    Metadata::Compose {
                        file,
                        pick,
                        update,
                        mixed,
                    } => {
                        if options.language.is_some() || options.spoiler_level.is_some() {
                            return Err("离线组合不能更改刮削偏好".into());
                        }
                        let data = crate::compose::compose(file, pick, update, mixed)?;
                        return Ok(Action::Local(data.to_string()));
                    }
                    Metadata::Search {
                        mixed,
                        query,
                        source,
                        limit,
                    } => MetadataOperation::Search {
                        steam_app_id: mixed.steam_app_id,
                        sources: mixed.sources,
                        query,
                        source,
                        limit,
                    },
                    Metadata::Get {
                        source: Some(source),
                        external_id: Some(external_id),
                        expand: false,
                        ..
                    } => MetadataOperation::Get {
                        source,
                        external_id,
                    },
                    Metadata::Get {
                        source,
                        external_id,
                        mut pick,
                        expand,
                    } => {
                        if let (Some(source), Some(id)) = (source, external_id) {
                            pick.push(format!("{source}:{id}"));
                        }
                        MetadataOperation::Resolve {
                            picks: pick,
                            expand,
                        }
                    }
                },
                language: options.language,
                spoiler_level: options.spoiler_level,
            },
            Command::Savedata { game_id } => Request::Savedata { game_id },
            Command::Steam {
                exclude_existing,
                shortcut,
            } => Request::Steam {
                exclude_existing,
                shortcut: shortcut
                    .map(std::path::absolute)
                    .transpose()
                    .map_err(|e| format!("解析快捷方式路径失败: {e}"))?,
            },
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
                Games::Launch { id, elapsed } => Request::GameLaunch { id, elapsed },
                Games::Stop { id } => Request::GameStop { id },
                Games::Running => Request::GamesRunning,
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
                Games::Update { id, file } => {
                    let mut updates = read_json(file)?;
                    resolve_cover_path(&mut updates)?;
                    Request::GameUpdate { id, updates }
                }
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

// 常驻主程序的工作目录可能与 CLI 不同。只转换本次导入的封面，保留游戏路径配置。
fn resolve_cover_path(updates: &mut serde_json::Value) -> Result<(), String> {
    if let Some(serde_json::Value::String(path)) = updates.get_mut("custom_cover_path")
        && !std::path::Path::new(path).is_absolute()
    {
        *path = std::path::absolute(path.as_str())
            .map_err(|e| format!("解析封面路径失败: {e}"))?
            .into_os_string()
            .into_string()
            .map_err(|_| "封面路径必须为 UTF-8")?;
    }
    Ok(())
}

pub(crate) fn read_json(path: PathBuf) -> Result<serde_json::Value, String> {
    let file: Box<dyn Read> = if path == std::path::Path::new("-") {
        Box::new(std::io::stdin().lock())
    } else {
        Box::new(std::fs::File::open(path).map_err(|e| format!("无法打开输入文件: {e}"))?)
    };
    let mut bytes = Vec::new();
    file.take((MAX_REQUEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("无法读取输入文件: {e}"))?;
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err("输入超过 16 MiB".into());
    }
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(|e| format!("输入文件不是有效 JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Arguments, clap::Error> {
        Arguments::parse_cli(
            std::iter::once("reinacli")
                .chain(args.iter().copied())
                .map(OsString::from),
        )
    }

    #[test]
    fn expanded_and_explicit_lookups_are_mutually_exclusive() {
        let mixed = request(&[
            "reinacli", "metadata", "get", "--pick", "bgm:13", "--pick", "vndb:v4",
        ]);
        assert!(
            matches!(mixed, Request::Metadata { operation: MetadataOperation::Resolve { picks, expand: false }, .. } if picks == ["bgm:13", "vndb:v4"])
        );
        let expanded = request(&[
            "reinacli", "metadata", "get", "--source", "kun", "--id", "86", "--expand",
        ]);
        assert!(
            matches!(expanded, Request::Metadata { operation: MetadataOperation::Resolve { picks, expand: true }, .. } if picks == ["kun:86"])
        );
        assert!(parse(&["metadata", "get", "--pick", "kun:86", "--expand"]).is_err());
        assert!(parse(&["metadata", "get", "--source", "kun"]).is_err());
    }

    #[test]
    fn lookup_is_read_only_and_requires_a_supported_source() {
        let req = request(&[
            "reinacli", "metadata", "lookup", "--source", "bgm", "--id", "3154",
        ]);
        assert!(req.change().is_none());
        assert!(
            matches!(req, Request::Metadata {operation: MetadataOperation::Lookup{source, external_id}, ..} if source=="bgm" && external_id=="3154")
        );
        assert!(parse(&["metadata", "lookup", "--source", "kun", "--id", "60"]).is_err());
        assert!(parse(&["metadata", "lookup", "--source", "vndb"]).is_err());
    }

    #[test]
    fn steam_shortcut_and_search_accept_only_compatible_arguments() {
        let shortcut = request(&["reinacli", "steam", "--shortcut", "game.url"]);
        let path = std::env::current_dir().unwrap().join("game.url");
        assert!(matches!(shortcut, Request::Steam { shortcut: Some(p), .. } if p == path));
        for args in [
            "reinacli search Game --steam-app-id 412830",
            "reinacli metadata search Game --steam-app-id 412830 --sources kun,hikarinagi",
        ] {
            let lookup = request(&args.split_whitespace().collect::<Vec<_>>());
            assert!(matches!(
                lookup,
                Request::Metadata {
                    operation: MetadataOperation::Search {
                        steam_app_id: Some(412830),
                        ..
                    },
                    ..
                }
            ));
        }
        for invalid in [
            "steam --shortcut game.url --exclude-existing",
            "search --source kun --id 60 --steam-app-id 412830",
            "search Game --steam-app-id 0",
            "metadata search Game --steam-app-id 4294967296",
        ] {
            assert!(
                parse(&invalid.split_whitespace().collect::<Vec<_>>()).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn standalone_search_uses_only_read_only_metadata_operations() {
        let name = request(&["reinacli", "search", "CLANNAD"]);
        assert!(name.change().is_none());
        assert!(
            matches!(name, Request::Metadata { operation: MetadataOperation::Search { query, source, limit: 10, .. }, .. } if query == "CLANNAD" && source == "mixed")
        );
        let id = request(&["reinacli", "search", "--source", "vndb", "--id", "v4"]);
        assert!(id.change().is_none());
        assert!(
            matches!(id, Request::Metadata { operation: MetadataOperation::Get { source, external_id }, .. } if source == "vndb" && external_id == "v4")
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

    fn request(args: &[&str]) -> Request {
        match Arguments::parse_cli(args.iter().map(Into::into))
            .unwrap()
            .into_action()
            .unwrap()
        {
            Action::Request(request) => request,
            Action::Local(_) => panic!("应生成服务端请求"),
        }
    }

    #[test]
    fn guide_is_local_and_all_includes_each_topic_once() {
        use clap::ValueEnum;

        let guide = |args: &[&str]| {
            let Action::Local(text) = parse(args).unwrap().into_action().unwrap() else {
                panic!("指南不应连接主程序");
            };
            text
        };
        let overview = guide(&["guide"]);
        let json = guide(&["--json", "guide", "--all"]);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let full = value["guide"].as_str().unwrap();
        assert!(full.starts_with(&overview));
        for topic in crate::guide::Topic::value_variants() {
            let name = topic.to_possible_value().unwrap();
            let topic = name.get_name();
            let page = guide(&["guide", topic]);
            assert!(overview.contains(&format!("reinacli guide {topic}")));
            assert!(!overview.contains(&page));
            assert_eq!(full.matches(&page).count(), 1);
        }
        assert!(parse(&["guide", "--all", "games"]).is_err());
        assert!(parse(&["guide", "unknown"]).is_err());
    }

    #[test]
    fn game_updates_resolve_only_relative_cover_paths_in_the_client() {
        use serde_json::json;

        let mut patch = json!({
            "custom_cover_path": "images/封面.png",
            "localpath": "%GAME_ROOT%/game",
            "savepath": "saves"
        });
        resolve_cover_path(&mut patch).unwrap();
        let expected = std::env::current_dir()
            .unwrap()
            .join("images")
            .join("封面.png");
        assert_eq!(patch["custom_cover_path"], json!(expected));
        assert_eq!(patch["localpath"], "%GAME_ROOT%/game");
        assert_eq!(patch["savepath"], "saves");

        for original in [patch, json!({"custom_cover_path":null}), json!({"clear":2})] {
            let mut updates = original.clone();
            resolve_cover_path(&mut updates).unwrap();
            assert_eq!(updates, original);
        }
    }

    #[test]
    fn scans_resolve_relative_paths_in_the_client() {
        let scan = request(&["reinacli", "scan", "games"]);
        assert!(scan.change().is_none());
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
        assert!(add.change().is_some());
        assert!(matches!(
            add,
            Request::StatsAddSession {
                game_id: 42,
                start_time: 1700000000,
                duration: 25
            }
        ));
        assert!(
            request(&["reinacli", "stats", "delete-session", "11"])
                .change()
                .is_some()
        );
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
        assert!(range.change().is_none());
        assert!(matches!(range, Request::StatsDistribution { game_ids, .. } if game_ids == [3, 5]));
    }

    #[test]
    fn existing_filters_and_empty_membership_commands_map_to_explicit_requests() {
        let filters = request(&[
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
        ]);
        let Request::GamesList { options, .. } = filters else {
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
            .into_action()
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
                arguments.into_action().unwrap(),
                Action::Request(Request::GameGet { id: 7 })
            ));
        }
        assert!(
            !Arguments::try_parse_from(["reinacli", "ping"])
                .unwrap()
                .json
        );
    }
}
