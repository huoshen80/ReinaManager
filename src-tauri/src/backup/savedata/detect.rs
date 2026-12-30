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
    "webview2",
    "ebwebview",
    "antigravity",
    "cursor",
    "steam",
    "nvidia",
    "amd",
    "intel",
    "directx",
    "d3dscache",
    "glcache",
    "vkcache",
    "shader",
    "shadercache",
    "temp",
    "tmp",
    "cache",
    "caches",
    "gpucache",
    "code cache",
    "crashdumps",
    "crashpad",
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
    "node_modules",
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

const SAVE_EXT_HINTS: &[&str] = &[
    "sav", "save", "dat", "bin", "ksd", "rsv", "rpgsave", "json", "ini", "cfg", "xml", "slot",
    "gsv", "arc",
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
}

struct CandidateBucket {
    kind: ScanRootKind,
    changed_file_count: usize,
    latest_mtime: i64,
    has_save_ext: bool,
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
    let game_dir_for_task = game_dir.clone();
    tokio::task::spawn_blocking(move || {
        scan_candidates_in_roots(
            &roots,
            game_dir_for_task.as_deref(),
            &excluded_roots,
            &keywords,
            session_start_time,
        )
    })
    .await
    .map_err(|error| format!("扫描候选存档路径任务失败: {error}"))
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
            let score = score_candidate(&path, &bucket, keywords);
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
                if EXCLUDED_DIRS.iter().any(|blocked| *blocked == lower) {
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
            .map(|s| s.to_lowercase())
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
        let has_save_ext = SAVE_EXT_HINTS.iter().any(|hint| *hint == ext);
        let bucket = buckets.entry(target).or_insert_with(|| CandidateBucket {
            kind: root.kind,
            changed_file_count: 0,
            latest_mtime: mtime,
            has_save_ext: false,
            sample_files: Vec::new(),
        });
        bucket.changed_file_count += 1;
        bucket.latest_mtime = bucket.latest_mtime.max(mtime);
        bucket.has_save_ext |= has_save_ext;
        if bucket.sample_files.len() < 3
            && !bucket.sample_files.iter().any(|item| item == file_name)
        {
            bucket.sample_files.push(file_name.to_string());
        }
    }
}

fn score_candidate(path: &Path, bucket: &CandidateBucket, keywords: &[String]) -> i32 {
    let mut score = match bucket.kind {
        ScanRootKind::GameDir => 35,
        ScanRootKind::DocumentsOrSavedGames => 15,
        ScanRootKind::AppData => 10,
    };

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

    let matches_keyword = keywords.iter().any(|keyword| {
        components_lower
            .iter()
            .any(|component| component.contains(keyword))
    });
    if matches_keyword {
        score += 40;
    }

    if bucket.has_save_ext {
        score += 25;
    }

    if (1..=30).contains(&bucket.changed_file_count) {
        score += 10;
    } else if bucket.changed_file_count > 100 {
        score -= 30;
    }

    score
}

fn is_dangerous_path(path: &Path, dangerous_roots: &[PathBuf]) -> bool {
    if path.parent().is_none() {
        return true;
    }
    dangerous_roots
        .iter()
        .any(|danger| paths_equal(path, danger))
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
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
    fn ranks_matching_save_dirs_and_filters_noise() {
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
        assert!(
            candidates
                .iter()
                .all(|c| !c.resolved_path.contains("Chrome") && !c.resolved_path.ends_with(".log"))
        );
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
}
