use super::archive::system_time_to_unix_secs;
use super::fs_safety::reject_path_redirector;
use super::maintenance::resolve_savedata_backup_root;
use crate::database::repository::games_repository::GamesRepository;
use sea_orm::DatabaseConnection;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{State, command};

const MAX_SCAN_DEPTH: usize = 4;
const MAX_SCAN_DURATION: Duration = Duration::from_secs(3);
const MAX_CANDIDATES: usize = 6;
const MTIME_TOLERANCE_SECS: i64 = 2;

const MATCH_SOURCE_ENGINE: &str = "engine_match";
const MATCH_SOURCE_SESSION: &str = "session_write";

const EXCLUDED_DIRS: &[&str] = &[
    "google",
    "microsoft",
    "mozilla",
    "chromium",
    "edge",
    "chrome",
    "firefox",
    "discord",
    "slack",
    "vscode",
    "code",
    "electron",
    "cef",
    "antigravity",
    "cursor",
    "steam",
    "nvidia",
    "nvidia corporation",
    "amd",
    "intel",
    "directx",
    "vulkan",
    "mesa",
    "fontconfig",
    "shader",
    "temp",
    "tmp",
    "logs",
    "log",
    "packages",
    "windows",
    "pip",
    "npm",
    "pnpm",
    "yarn",
    "cargo",
    "rustup",
    "jetbrains",
    "tencent",
    "wechat",
    "qq",
    "dingtalk",
    "feishu",
    "obs-studio",
    "telegram desktop",
    "reinamanager",
    ".git",
    "git",
    "github",
    "github desktop",
    "node_modules",
    "notion",
    "obsidian",
    "spotify",
    "adobe",
    "epicgameslauncher",
    "battlenet",
    "origin",
    "ubisoft",
    "riot games",
    "roblox",
    "minecraft",
    "curseforge",
    "overwolf",
    "razer",
    "logitech",
    "corsair",
    "steelseries",
    "asus",
    "msi",
    "gigabyte",
    "onedrive",
    "dropbox",
    "icloud",
    "baidunetdisk",
    "quark",
    "aliyun",
    "115",
    "bilibili",
    "netease",
    "kugou",
    "clash",
    "v2ray",
    "mihomo",
    "flclash",
    "nekoray",
    "wallpaper_engine",
    "sandboxie",
    "vmware",
    "virtualbox",
    "docker",
    "wsl",
    "python",
    "anaconda",
    "miniconda",
    "uv",
    "gradle",
    "maven",
    "dotnet",
    "nuget",
    "composer",
    "scoop",
    "chocolatey",
    "winget",
];

const EXCLUDED_DIR_SUBSTRINGS: &[&str] = &[
    "cache",
    "crash",
    "updater",
    "telemetry",
    "analytics",
    "webview",
];

const EXCLUDED_EXTS: &[&str] = &[
    "tmp", "log", "lock", "ldb", "wal", "shm", "journal", "exe", "dll", "pdb", "dmp", "etl",
    "evtx", "pf", "lnk",
];

const SAVE_NAME_HINTS: &[&str] = &[
    "save",
    "savedata",
    "saves",
    "userdata",
    "profile",
    "slot",
    "record",
    "config",
    "セーブ",
];

const APPDATA_STRONG_DIR_HINTS: &[&str] = &["save", "savedata", "saves", "userdata", "セーブ"];

// 强存档扩展名：sav/save（通用/Ren'Py）、ksd（吉里吉里/KAG）、rsv（Artemis）、
// rpgsave/rvdata/rvdata2/rxdata（RPG Maker MV/MZ/VX/XP）、slot/gsv/qsv（Galgame 槽位）、
// ks/sl/dat（脚本/通用二进制存档）。
const STRONG_SAVE_EXTS: &[&str] = &[
    "sav", "save", "ksd", "rsv", "rpgsave", "rvdata", "rvdata2", "rxdata", "slot", "gsv", "qsv",
    "ks", "sl", "dat",
];

const WEAK_CONFIG_EXTS: &[&str] = &["json", "ini", "cfg", "xml", "bin"];

// 常见游戏与视觉小说引擎位于安装目录内的存档子目录：
// - savedata / save / saves / save_data / userdata / sav：吉里吉里、Artemis、BGI/Ethornell、QLIE、Siglus、Yuris、CatSystem2 等
// - data/savedata / data/save：部分自研/BGI/CatSystem2 变体结构
// - www/save：RPG Maker MV/MZ 部署结构
// - game/saves：Ren'Py 本地存档结构
const COMMON_ENGINE_SAVE_SUBDIRS: &[&str] = &[
    "savedata",
    "save",
    "saves",
    "save_data",
    "userdata",
    "sav",
    "data/savedata",
    "data/save",
    "www/save",
    "game/saves",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanRootKind {
    GameDir,
    DocumentsOrSavedGames,
    AppData,
}

#[derive(Debug, Clone)]
struct ScanRoot {
    path: PathBuf,
    kind: ScanRootKind,
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedataCandidate {
    pub path: String,
    pub resolved_path: String,
    pub score: i32,
    pub changed_file_count: usize,
    pub latest_mtime: i64,
    pub sample_files: Vec<String>,
    pub match_source: String,
}

struct CandidateBucket {
    kind: ScanRootKind,
    changed_file_count: usize,
    latest_mtime: i64,
    has_strong_save_ext: bool,
    has_weak_config_ext: bool,
    sample_files: Vec<String>,
}

#[command]
pub async fn scan_savedata_candidates(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
    session_start_time: i64,
) -> Result<Vec<SavedataCandidate>, String> {
    let Some(game) = GamesRepository::find_by_id(&db, game_id)
        .await
        .map_err(|error| format!("读取游戏信息失败: {error}"))?
    else {
        return Ok(Vec::new());
    };

    let game_dir = game
        .localpath
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(|value| reina_path::resolve_user_path(value).ok());

    let mut raw_keywords = Vec::new();
    raw_keywords.extend(game.display.name);
    raw_keywords.extend(game.display.name_cn);
    raw_keywords.extend(game.display.developer);
    raw_keywords.extend(game.display.search_names);
    raw_keywords.extend(game.display.developers);
    if let Some(dir) = &game_dir
        && let Some(name) = dir.file_name().and_then(|s| s.to_str())
    {
        raw_keywords.push(name.to_string());
    }
    let keywords = normalize_keywords(&raw_keywords);

    let mut excluded_roots = Vec::new();
    if let Ok(base_dir) = reina_path::get_base_data_dir() {
        excluded_roots.push(base_dir);
    }
    if let Ok(backup_root) = resolve_savedata_backup_root(&db).await {
        excluded_roots.push(backup_root);
    }

    let roots = collect_scan_roots(game_dir.as_deref());
    let (locallow_root, appdata_root) = collect_engine_roots();
    tokio::task::spawn_blocking(move || {
        let mut merged: HashMap<String, SavedataCandidate> = HashMap::new();
        if let Some(dir) = game_dir.as_deref() {
            for candidate in detect_engine_candidates(
                dir,
                locallow_root.as_deref(),
                appdata_root.as_deref(),
                &keywords,
            ) {
                merge_candidate(&mut merged, candidate);
            }
        }
        if session_start_time > 0 {
            for candidate in scan_candidates_in_roots(
                &roots,
                game_dir.as_deref(),
                &excluded_roots,
                &keywords,
                session_start_time,
            ) {
                merge_candidate(&mut merged, candidate);
            }
        }
        let mut candidates = merged.into_values().collect::<Vec<_>>();
        candidates.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.latest_mtime.cmp(&a.latest_mtime))
        });
        candidates.truncate(MAX_CANDIDATES);
        candidates
    })
    .await
    .map_err(|error| format!("扫描候选存档路径任务失败: {error}"))
}

fn merge_candidate(map: &mut HashMap<String, SavedataCandidate>, incoming: SavedataCandidate) {
    let key = candidate_key(&incoming.resolved_path);
    match map.get_mut(&key) {
        Some(existing) => {
            if incoming.score > existing.score {
                let keep_engine = existing.match_source == MATCH_SOURCE_ENGINE
                    || incoming.match_source == MATCH_SOURCE_ENGINE;
                *existing = incoming;
                if keep_engine {
                    existing.match_source = MATCH_SOURCE_ENGINE.to_string();
                }
            } else if incoming.match_source == MATCH_SOURCE_ENGINE {
                existing.match_source = MATCH_SOURCE_ENGINE.to_string();
            }
        }
        None => {
            map.insert(key, incoming);
        }
    }
}

fn candidate_key(path: &str) -> String {
    #[cfg(windows)]
    {
        path.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        path.to_string()
    }
}

fn collect_engine_roots() -> (Option<PathBuf>, Option<PathBuf>) {
    #[cfg(target_os = "windows")]
    {
        let locallow = std::env::var("USERPROFILE")
            .ok()
            .map(|p| PathBuf::from(p).join("AppData").join("LocalLow"));
        let appdata = std::env::var("APPDATA").ok().map(PathBuf::from);
        (locallow, appdata)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = std::env::var("HOME").ok().map(PathBuf::from);
        let unity = home.as_ref().map(|h| h.join(".config").join("unity3d"));
        let renpy = home.map(|h| h.join(".renpy"));
        (unity, renpy)
    }
}

fn detect_engine_candidates(
    game_dir: &Path,
    locallow_root: Option<&Path>,
    appdata_root: Option<&Path>,
    keywords: &[String],
) -> Vec<SavedataCandidate> {
    let mut results = Vec::new();
    if !game_dir.is_dir() {
        return results;
    }
    let game_dir_str = game_dir.to_string_lossy().into_owned();
    let overrides = [("GAMEDIR", game_dir_str.as_str())];

    // Unity 引擎：通过 *_Data/app.info 读取公司名与产品名，定位 LocalLow（Linux 为 ~/.config/unity3d）存档目录。
    if let Some(unity_root) = locallow_root
        && let Ok(entries) = fs::read_dir(game_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if !name_str.ends_with("_Data") {
                continue;
            }
            let app_info = path.join("app.info");
            let Ok(content) = fs::read_to_string(&app_info) else {
                continue;
            };
            let mut lines = content
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty());
            if let (Some(company), Some(product)) = (lines.next(), lines.next()) {
                let candidate_dir = unity_root.join(company).join(product);
                if let Some(candidate) = build_engine_candidate(&candidate_dir, 120, &overrides) {
                    results.push(candidate);
                }
            }
        }
    }

    // 游戏目录内常见存档子目录（吉里吉里、Artemis、BGI、QLIE、Siglus、Yuris、CatSystem2、RPG Maker、Ren'Py 等）。
    for rel in COMMON_ENGINE_SAVE_SUBDIRS {
        if let Some(candidate_dir) = find_subdir_case_insensitive(game_dir, rel)
            && let Some(candidate) = build_engine_candidate(&candidate_dir, 95, &overrides)
        {
            results.push(candidate);
        }
    }

    // Ren'Py 全局存档目录：Windows 为 %APPDATA%\RenPy，Linux 为 ~/.renpy。
    if game_dir.join("renpy").is_dir()
        && let Some(root) = appdata_root
    {
        #[cfg(target_os = "windows")]
        let renpy_dir = root.join("RenPy");
        #[cfg(not(target_os = "windows"))]
        let renpy_dir = root.to_path_buf();
        if let Ok(entries) = fs::read_dir(renpy_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let lower = name.to_lowercase();
                if keywords.iter().any(|kw| lower.contains(kw))
                    && let Some(candidate) = build_engine_candidate(&path, 100, &overrides)
                {
                    results.push(candidate);
                }
            }
        }
    }

    results
}

fn build_engine_candidate(
    dir: &Path,
    score: i32,
    overrides: &[(&str, &str)],
) -> Option<SavedataCandidate> {
    let metadata = fs::symlink_metadata(dir).ok()?;
    if !metadata.is_dir() || reject_path_redirector(&metadata, dir).is_err() {
        return None;
    }
    let mut count = 0usize;
    let mut latest_mtime = 0i64;
    let mut sample_files = Vec::new();
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_lowercase)
            .unwrap_or_default();
        if EXCLUDED_EXTS.iter().any(|blocked| *blocked == ext) {
            continue;
        }
        count += 1;
        if let Some(mtime) = meta.modified().ok().and_then(system_time_to_unix_secs) {
            latest_mtime = latest_mtime.max(mtime);
        }
        if sample_files.len() < 3
            && let Some(name) = path.file_name().and_then(|s| s.to_str())
        {
            sample_files.push(name.to_string());
        }
    }
    if count == 0 {
        return None;
    }
    let resolved_path = dir.to_string_lossy().into_owned();
    let folded = reina_path::fold_user_path(&resolved_path, overrides);
    Some(SavedataCandidate {
        path: folded,
        resolved_path,
        score,
        changed_file_count: count,
        latest_mtime,
        sample_files,
        match_source: MATCH_SOURCE_ENGINE.to_string(),
    })
}

fn collect_scan_roots(game_dir: Option<&Path>) -> Vec<ScanRoot> {
    let mut roots = Vec::new();
    if let Some(dir) = game_dir
        && dir.is_dir()
    {
        roots.push(ScanRoot {
            path: dir.to_path_buf(),
            kind: ScanRootKind::GameDir,
        });
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            push_existing_root(&mut roots, PathBuf::from(appdata), ScanRootKind::AppData);
        }
        if let Ok(local_appdata) = std::env::var("LOCALAPPDATA") {
            let local_path = PathBuf::from(&local_appdata);
            push_existing_root(
                &mut roots,
                local_path.join("VirtualStore"),
                ScanRootKind::AppData,
            );
            push_existing_root(&mut roots, local_path, ScanRootKind::AppData);
        }
        if let Ok(user_profile) = std::env::var("USERPROFILE") {
            let profile = PathBuf::from(user_profile);
            push_existing_root(
                &mut roots,
                profile.join("Saved Games"),
                ScanRootKind::DocumentsOrSavedGames,
            );
            push_existing_root(
                &mut roots,
                profile.join("Documents"),
                ScanRootKind::DocumentsOrSavedGames,
            );
            push_existing_root(
                &mut roots,
                profile.join("AppData").join("LocalLow"),
                ScanRootKind::AppData,
            );
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(data_home) = std::env::var("XDG_DATA_HOME") {
            push_existing_root(&mut roots, PathBuf::from(data_home), ScanRootKind::AppData);
        } else if let Ok(home) = std::env::var("HOME") {
            push_existing_root(
                &mut roots,
                PathBuf::from(&home).join(".local").join("share"),
                ScanRootKind::AppData,
            );
        }
        if let Ok(config_home) = std::env::var("XDG_CONFIG_HOME") {
            push_existing_root(
                &mut roots,
                PathBuf::from(config_home),
                ScanRootKind::AppData,
            );
        } else if let Ok(home) = std::env::var("HOME") {
            push_existing_root(
                &mut roots,
                PathBuf::from(&home).join(".config"),
                ScanRootKind::AppData,
            );
        }
        if let Ok(home) = std::env::var("HOME") {
            push_existing_root(
                &mut roots,
                PathBuf::from(home)
                    .join(".wine")
                    .join("drive_c")
                    .join("users"),
                ScanRootKind::AppData,
            );
        }
    }

    roots
}

fn push_existing_root(roots: &mut Vec<ScanRoot>, path: PathBuf, kind: ScanRootKind) {
    if path.is_dir()
        && !roots
            .iter()
            .any(|existing| paths_equal(&existing.path, &path))
    {
        roots.push(ScanRoot { path, kind });
    }
}

fn scan_candidates_in_roots(
    roots: &[ScanRoot],
    game_dir: Option<&Path>,
    excluded_roots: &[PathBuf],
    keywords: &[String],
    session_start_time: i64,
) -> Vec<SavedataCandidate> {
    let deadline = Instant::now() + MAX_SCAN_DURATION;
    let min_mtime = session_start_time.saturating_sub(MTIME_TOLERANCE_SECS);
    let mut buckets: HashMap<PathBuf, CandidateBucket> = HashMap::new();
    let mut dangerous_roots: Vec<PathBuf> = roots.iter().map(|root| root.path.clone()).collect();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        dangerous_roots.push(PathBuf::from(profile));
    }
    if let Ok(home) = std::env::var("HOME") {
        dangerous_roots.push(PathBuf::from(home));
    }
    if let Some(dir) = game_dir {
        dangerous_roots.push(dir.to_path_buf());
    }

    for root in roots {
        if Instant::now() > deadline {
            break;
        }
        walk_root(
            &root.path,
            root,
            0,
            deadline,
            min_mtime,
            excluded_roots,
            &mut buckets,
        );
    }

    let overrides_storage = game_dir.map(|dir| dir.to_string_lossy().into_owned());
    let overrides: Vec<(&str, &str)> = overrides_storage
        .as_deref()
        .map(|dir| vec![("GAMEDIR", dir)])
        .unwrap_or_default();

    let mut candidates = buckets
        .into_iter()
        .filter_map(|(path, bucket)| {
            if is_dangerous_path(&path, &dangerous_roots) {
                return None;
            }
            let score = score_candidate(&path, &bucket, keywords)?;
            if score <= 0 {
                return None;
            }
            let resolved_path = path.to_string_lossy().into_owned();
            let folded = reina_path::fold_user_path(&resolved_path, &overrides);
            Some(SavedataCandidate {
                path: folded,
                resolved_path,
                score,
                changed_file_count: bucket.changed_file_count,
                latest_mtime: bucket.latest_mtime,
                sample_files: bucket.sample_files,
                match_source: MATCH_SOURCE_SESSION.to_string(),
            })
        })
        .collect::<Vec<_>>();

    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.latest_mtime.cmp(&a.latest_mtime))
    });
    candidates.truncate(MAX_CANDIDATES);
    candidates
}

fn walk_root(
    current: &Path,
    root: &ScanRoot,
    depth: usize,
    deadline: Instant,
    min_mtime: i64,
    excluded_roots: &[PathBuf],
    buckets: &mut HashMap<PathBuf, CandidateBucket>,
) {
    if depth > MAX_SCAN_DEPTH || Instant::now() > deadline {
        return;
    }
    if excluded_roots
        .iter()
        .any(|excluded| path_starts_with(current, excluded))
    {
        return;
    }
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        if Instant::now() > deadline {
            return;
        }
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if reject_path_redirector(&metadata, &path).is_err() {
            continue;
        }
        if metadata.is_dir() {
            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                let lower = name.to_lowercase();
                if EXCLUDED_DIRS.iter().any(|blocked| *blocked == lower)
                    || EXCLUDED_DIR_SUBSTRINGS
                        .iter()
                        .any(|needle| lower.contains(needle))
                {
                    continue;
                }
            }
            walk_root(
                &path,
                root,
                depth + 1,
                deadline,
                min_mtime,
                excluded_roots,
                buckets,
            );
            continue;
        }
        if !metadata.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_lowercase)
            .unwrap_or_default();
        if EXCLUDED_EXTS.iter().any(|blocked| *blocked == ext) {
            continue;
        }
        let Some(mtime) = metadata.modified().ok().and_then(system_time_to_unix_secs) else {
            continue;
        };
        if mtime < min_mtime {
            continue;
        }

        let target = if root.kind == ScanRootKind::GameDir && depth == 0 {
            path.clone()
        } else {
            current.to_path_buf()
        };
        let is_strong = is_strong_save_ext(&ext);
        let is_weak = WEAK_CONFIG_EXTS.iter().any(|hint| *hint == ext);
        let bucket = buckets.entry(target).or_insert_with(|| CandidateBucket {
            kind: root.kind,
            changed_file_count: 0,
            latest_mtime: mtime,
            has_strong_save_ext: false,
            has_weak_config_ext: false,
            sample_files: Vec::new(),
        });
        bucket.changed_file_count += 1;
        bucket.latest_mtime = bucket.latest_mtime.max(mtime);
        bucket.has_strong_save_ext |= is_strong;
        bucket.has_weak_config_ext |= is_weak;
        if bucket.sample_files.len() < 3
            && !bucket.sample_files.iter().any(|item| item == file_name)
        {
            bucket.sample_files.push(file_name.to_string());
        }
    }
}

fn is_strong_save_ext(ext: &str) -> bool {
    if STRONG_SAVE_EXTS.contains(&ext) {
        return true;
    }
    // 兼容 s00-s99、q00-q99 等数字存档槽位扩展名。
    let bytes = ext.as_bytes();
    bytes.len() == 3
        && matches!(bytes[0], b's' | b'q')
        && bytes[1].is_ascii_digit()
        && bytes[2].is_ascii_digit()
}

fn score_candidate(path: &Path, bucket: &CandidateBucket, keywords: &[String]) -> Option<i32> {
    let components_lower = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(s) => s.to_str().map(str::to_lowercase),
            _ => None,
        })
        .collect::<Vec<_>>();
    let tail_lower = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default();

    let matches_keyword = keywords.iter().any(|keyword| {
        components_lower
            .iter()
            .any(|component| component.contains(keyword))
    });
    let tail_matches_strong_save = APPDATA_STRONG_DIR_HINTS
        .iter()
        .any(|hint| tail_lower.contains(hint));

    // AppData 下后台常驻软件写入频繁，未命中游戏关键词且非典型强存档目录时直接丢弃。
    if bucket.kind == ScanRootKind::AppData
        && !matches_keyword
        && !(tail_matches_strong_save && bucket.has_strong_save_ext)
    {
        return None;
    }

    let mut score = match bucket.kind {
        ScanRootKind::GameDir => 35,
        ScanRootKind::DocumentsOrSavedGames => 15,
        ScanRootKind::AppData => 10,
    };

    let name_matches_save_hint = SAVE_NAME_HINTS.iter().any(|hint| {
        tail_lower.contains(hint)
            || bucket
                .sample_files
                .iter()
                .any(|f| f.to_lowercase().contains(hint))
    });
    if name_matches_save_hint {
        score += 30;
    }

    if matches_keyword {
        score += 40;
    }

    if bucket.has_strong_save_ext {
        score += 25;
    } else if bucket.has_weak_config_ext {
        score += 5;
    }

    if (1..=30).contains(&bucket.changed_file_count) {
        score += 10;
    } else if bucket.changed_file_count > 100 {
        score -= 30;
    }

    Some(score)
}

fn is_dangerous_path(path: &Path, dangerous_roots: &[PathBuf]) -> bool {
    if path.parent().is_none() {
        return true;
    }
    dangerous_roots
        .iter()
        .any(|danger| paths_equal(path, danger))
}

fn find_subdir_case_insensitive(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut current = base.to_path_buf();
    for segment in rel.split('/') {
        let entries = fs::read_dir(&current).ok()?;
        let next = entries.flatten().find_map(|entry| {
            let name = entry.file_name();
            name.to_str()
                .filter(|s| s.eq_ignore_ascii_case(segment))
                .map(|_| entry.path())
        })?;
        current = next;
    }
    Some(current)
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    candidate_key(&left.to_string_lossy()) == candidate_key(&right.to_string_lossy())
}

fn path_starts_with(path: &Path, prefix: &Path) -> bool {
    let mut p_iter = path.components();
    for pref in prefix.components() {
        let Some(part) = p_iter.next() else {
            return false;
        };
        #[cfg(windows)]
        let same = part
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&pref.as_os_str().to_string_lossy());
        #[cfg(not(windows))]
        let same = part == pref;
        if !same {
            return false;
        }
    }
    true
}

fn normalize_keywords(raw: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for item in raw {
        let trimmed = item.trim().to_lowercase();
        if trimmed.chars().count() >= 2 && seen.insert(trimmed.clone()) {
            result.push(trimmed);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "reina_detect_{name}_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn write_with_mtime(path: &Path, content: &[u8], unix_secs: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(unix_secs))
            .unwrap();
    }

    #[test]
    fn ranks_matching_save_dirs_and_filters_desktop_noise() {
        let root = temp_root("rank");
        let game_dir = root.join("MyGame");
        let appdata = root.join("AppData");
        let start = 1_700_000_000i64;

        write_with_mtime(
            &game_dir.join("savedata/slot1.sav"),
            b"save",
            (start + 10) as u64,
        );
        write_with_mtime(
            &appdata.join("CoolStudio/MyGame/save01.dat"),
            b"save",
            (start + 12) as u64,
        );
        write_with_mtime(
            &appdata.join("GitHub Desktop/config.json"),
            b"{}",
            (start + 14) as u64,
        );
        write_with_mtime(
            &appdata.join("Notion/state.json"),
            b"{}",
            (start + 14) as u64,
        );
        write_with_mtime(
            &appdata.join("RandomUnknownApp/settings.json"),
            b"{}",
            (start + 14) as u64,
        );
        write_with_mtime(
            &appdata.join("Google/Chrome/data.dat"),
            b"noise",
            (start + 15) as u64,
        );
        write_with_mtime(&game_dir.join("debug.log"), b"noise", (start + 15) as u64);
        write_with_mtime(
            &appdata.join("OtherApp/old.sav"),
            b"old",
            (start - 100) as u64,
        );

        let roots = vec![
            ScanRoot {
                path: game_dir.clone(),
                kind: ScanRootKind::GameDir,
            },
            ScanRoot {
                path: appdata.clone(),
                kind: ScanRootKind::AppData,
            },
        ];
        let keywords = normalize_keywords(&["MyGame".to_string(), "CoolStudio".to_string()]);
        let candidates = scan_candidates_in_roots(&roots, Some(&game_dir), &[], &keywords, start);

        assert_eq!(candidates.len(), 2);
        assert!(candidates.iter().all(|c| {
            !c.resolved_path.contains("Chrome")
                && !c.resolved_path.contains("GitHub Desktop")
                && !c.resolved_path.contains("Notion")
                && !c.resolved_path.contains("RandomUnknownApp")
                && !c.resolved_path.ends_with(".log")
        }));
        assert!(
            candidates
                .iter()
                .any(|c| c.resolved_path.ends_with("savedata") && c.path.contains("GAMEDIR"))
        );
        assert!(
            candidates
                .iter()
                .any(|c| c.resolved_path.contains("CoolStudio"))
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn detects_unity_and_common_engine_save_dirs_without_session_writes() {
        let root = temp_root("engine");
        let game_dir = root.join("UnityNovel");
        let locallow = root.join("LocalLow");

        let app_info = game_dir.join("UnityNovel_Data/app.info");
        fs::create_dir_all(app_info.parent().unwrap()).unwrap();
        fs::write(&app_info, "TestStudio\nTestProduct\n").unwrap();

        let unity_save = locallow.join("TestStudio/TestProduct/save01.dat");
        fs::create_dir_all(unity_save.parent().unwrap()).unwrap();
        fs::write(&unity_save, b"unity").unwrap();

        let rpg_save = game_dir.join("www/save/file1.rpgsave");
        fs::create_dir_all(rpg_save.parent().unwrap()).unwrap();
        fs::write(&rpg_save, b"rpg").unwrap();

        let candidates = detect_engine_candidates(&game_dir, Some(&locallow), None, &[]);
        assert!(candidates.iter().any(|c| {
            c.resolved_path.contains("TestProduct") && c.match_source == MATCH_SOURCE_ENGINE
        }));
        assert!(candidates.iter().any(|c| {
            c.resolved_path.ends_with("save")
                && c.path.contains("GAMEDIR")
                && c.match_source == MATCH_SOURCE_ENGINE
        }));

        fs::remove_dir_all(root).unwrap();
    }
}
