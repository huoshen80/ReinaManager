use crate::backup::savedata::fs_safety::reject_path_redirector;
use crc32fast::Hasher;
use sevenz_rust2::{ArchiveEntry, ArchiveReader, Password};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::backup::savedata) enum SaveEntryKind {
    File,
    Directory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::backup::savedata) struct ArchiveSaveInfo {
    pub root_name: String,
    pub root_kind: SaveEntryKind,
    pub entry_count: usize,
    pub total_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::backup::savedata) struct LegacyArchiveInfo {
    pub entry_count: usize,
    pub total_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::backup::savedata) struct ArchiveContentSnapshot {
    pub root_kind: SaveEntryKind,
    #[allow(dead_code)]
    pub latest_mtime: Option<i64>,
    pub files: BTreeMap<String, (u64, Option<u64>)>,
    pub dirs: BTreeSet<String>,
}

pub(in crate::backup::savedata) fn is_rooted_v2_filename(name: &str) -> bool {
    name.starts_with("savedata_v2_") && name.ends_with(".7z")
}

pub(in crate::backup::savedata) fn inspect_archive_snapshot(
    path: &Path,
) -> Result<ArchiveContentSnapshot, String> {
    let mut reader = ArchiveReader::open(path, Password::empty())
        .map_err(|error| format!("打开备份归档失败: {error}"))?;
    let is_v2 = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_rooted_v2_filename);
    let root_kind = if is_v2 {
        inspect_rooted_archive(&mut reader)
            .map_err(|error| format!("备份预检失败: {error}"))?
            .root_kind
    } else {
        inspect_legacy_archive(&mut reader)
            .map_err(|error| format!("旧版备份预检失败: {error}"))?;
        SaveEntryKind::Directory
    };

    let mut files = BTreeMap::new();
    let mut dirs = BTreeSet::new();
    let mut latest_file_mtime: Option<i64> = None;
    let mut latest_dir_mtime: Option<i64> = None;

    for entry in &reader.archive().files {
        let mtime = entry
            .has_last_modified_date
            .then(|| system_time_to_unix_secs(SystemTime::from(entry.last_modified_date)))
            .flatten();
        if entry.is_directory {
            latest_dir_mtime = max_opt(latest_dir_mtime, mtime);
        } else {
            latest_file_mtime = max_opt(latest_file_mtime, mtime);
        }

        if is_v2 && entry.is_directory && !entry.name.contains(['/', '\\']) {
            continue;
        }
        let rel = normalize_snapshot_rel(&entry.name, is_v2);
        if rel.is_empty() {
            continue;
        }
        if entry.is_directory {
            dirs.insert(rel);
        } else {
            let crc = (entry.has_crc && entry.size > 0).then_some(entry.crc);
            files.insert(rel, (entry.size, crc));
        }
    }

    Ok(ArchiveContentSnapshot {
        root_kind,
        latest_mtime: latest_file_mtime.or(latest_dir_mtime),
        files,
        dirs,
    })
}

pub(in crate::backup::savedata) fn local_matches_snapshot(
    source_path: &Path,
    snapshot: &ArchiveContentSnapshot,
) -> Result<bool, String> {
    let metadata = fs::symlink_metadata(source_path)
        .map_err(|error| format!("读取存档路径失败 {}: {error}", source_path.display()))?;
    reject_path_redirector(&metadata, source_path)?;

    match snapshot.root_kind {
        SaveEntryKind::File => {
            if !metadata.is_file() || !snapshot.dirs.is_empty() || snapshot.files.len() != 1 {
                return Ok(false);
            }
            let Some((_, &(expected_size, expected_crc))) = snapshot.files.iter().next() else {
                return Ok(false);
            };
            if metadata.len() != expected_size {
                return Ok(false);
            }
            if let Some(crc) = expected_crc {
                return Ok(file_crc32(source_path)? == crc);
            }
            Ok(true)
        }
        SaveEntryKind::Directory => {
            if !metadata.is_dir() {
                return Ok(false);
            }
            let mut local_dirs = BTreeSet::new();
            let mut local_files = BTreeMap::new();
            collect_local_tree(source_path, "", &mut local_dirs, &mut local_files)?;
            if local_dirs != snapshot.dirs || local_files.len() != snapshot.files.len() {
                return Ok(false);
            }
            for (rel, (local_size, local_path)) in local_files {
                let Some(&(expected_size, expected_crc)) = snapshot.files.get(&rel) else {
                    return Ok(false);
                };
                if local_size != expected_size {
                    return Ok(false);
                }
                if let Some(crc) = expected_crc
                    && file_crc32(&local_path)? != crc
                {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

#[allow(dead_code)]
pub(in crate::backup::savedata) fn local_latest_mtime(
    source_path: &Path,
) -> Result<Option<i64>, String> {
    let metadata = fs::symlink_metadata(source_path)
        .map_err(|error| format!("读取存档路径失败 {}: {error}", source_path.display()))?;
    reject_path_redirector(&metadata, source_path)?;
    if metadata.is_file() {
        return Ok(metadata.modified().ok().and_then(system_time_to_unix_secs));
    }
    if !metadata.is_dir() {
        return Ok(None);
    }
    let mut latest_file: Option<i64> = None;
    let mut latest_dir: Option<i64> = None;
    collect_latest_mtime(source_path, &mut latest_file, &mut latest_dir)?;
    Ok(latest_file.or(latest_dir))
}

#[allow(dead_code)]
fn collect_latest_mtime(
    dir: &Path,
    latest_file: &mut Option<i64>,
    latest_dir: &mut Option<i64>,
) -> Result<(), String> {
    for entry in
        fs::read_dir(dir).map_err(|error| format!("读取目录失败 {}: {error}", dir.display()))?
    {
        let entry = entry.map_err(|error| format!("读取目录条目失败: {error}"))?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("读取存档条目失败 {}: {error}", path.display()))?;
        reject_path_redirector(&metadata, &path)?;
        let mtime = metadata.modified().ok().and_then(system_time_to_unix_secs);
        if metadata.is_dir() {
            *latest_dir = max_opt(*latest_dir, mtime);
            collect_latest_mtime(&path, latest_file, latest_dir)?;
        } else if metadata.is_file() {
            *latest_file = max_opt(*latest_file, mtime);
        }
    }
    Ok(())
}

fn collect_local_tree(
    dir: &Path,
    prefix: &str,
    dirs: &mut BTreeSet<String>,
    files: &mut BTreeMap<String, (u64, std::path::PathBuf)>,
) -> Result<(), String> {
    for entry in
        fs::read_dir(dir).map_err(|error| format!("读取目录失败 {}: {error}", dir.display()))?
    {
        let entry = entry.map_err(|error| format!("读取目录条目失败: {error}"))?;
        let name = entry
            .file_name()
            .to_str()
            .ok_or("存档路径包含无效文件名")?
            .to_string();
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("读取存档条目失败 {}: {error}", path.display()))?;
        reject_path_redirector(&metadata, &path)?;
        let raw_rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let key = snapshot_key(&raw_rel);
        if metadata.is_dir() {
            dirs.insert(key);
            collect_local_tree(&path, &raw_rel, dirs, files)?;
        } else if metadata.is_file() {
            files.insert(key, (metadata.len(), path));
        }
    }
    Ok(())
}

fn normalize_snapshot_rel(name: &str, strip_root: bool) -> String {
    let normalized = name.replace('\\', "/");
    let stripped = if strip_root {
        match normalized.split_once('/') {
            Some((_, rest)) => rest,
            None => normalized.as_str(),
        }
    } else {
        normalized.as_str()
    };
    snapshot_key(stripped)
}

fn snapshot_key(rel: &str) -> String {
    #[cfg(windows)]
    {
        rel.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        rel.to_string()
    }
}

fn file_crc32(path: &Path) -> Result<u64, String> {
    let mut file = File::open(path)
        .map_err(|error| format!("打开存档文件失败 {}: {error}", path.display()))?;
    let mut hasher = Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buf)
            .map_err(|error| format!("读取存档文件失败 {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(u64::from(hasher.finalize()))
}

fn system_time_to_unix_secs(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(dur) => i64::try_from(dur.as_secs()).ok(),
        Err(err) => i64::try_from(err.duration().as_secs())
            .ok()
            .map(|secs| -secs),
    }
}

fn max_opt(current: Option<i64>, candidate: Option<i64>) -> Option<i64> {
    match (current, candidate) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

const MAX_ENTRIES: usize = 100_000;
const MAX_SIZE: u64 = 128 * 1024 * 1024 * 1024;

pub(super) fn inspect_archive_path(
    path: &Path,
) -> Result<ArchiveSaveInfo, Box<dyn std::error::Error>> {
    let mut reader = ArchiveReader::open(path, Password::empty())?;
    inspect_rooted_archive(&mut reader)
}

pub(in crate::backup::savedata) fn inspect_rooted_archive<R: Read + Seek>(
    reader: &mut ArchiveReader<R>,
) -> Result<ArchiveSaveInfo, Box<dyn std::error::Error>> {
    inspect_rooted_entries(&reader.archive().files)
}

fn inspect_rooted_entries(
    entries: &[ArchiveEntry],
) -> Result<ArchiveSaveInfo, Box<dyn std::error::Error>> {
    let (parsed, total_size) = validate_entries(entries, false)?;
    let root_name = parsed[0].0[0].clone();
    let mut root_kind = None;
    for (components, is_directory) in &parsed {
        if components[0] != root_name {
            return Err("V2 存档归档必须只有一个顶层对象".into());
        }
        if components.len() == 1 && root_kind.replace(*is_directory).is_some() {
            return Err("V2 存档归档顶层对象重复".into());
        }
    }
    let root_is_directory = root_kind.ok_or("V2 存档归档缺少顶层对象")?;
    if !root_is_directory && parsed.iter().any(|(parts, _)| parts.len() > 1) {
        return Err("文件型存档不能包含子条目".into());
    }
    Ok(ArchiveSaveInfo {
        root_name,
        root_kind: if root_is_directory {
            SaveEntryKind::Directory
        } else {
            SaveEntryKind::File
        },
        entry_count: entries.len(),
        total_size,
    })
}

pub(in crate::backup::savedata) fn inspect_legacy_archive<R: Read + Seek>(
    reader: &mut ArchiveReader<R>,
) -> Result<LegacyArchiveInfo, Box<dyn std::error::Error>> {
    let (_, total_size) = validate_entries(&reader.archive().files, true)?;
    Ok(LegacyArchiveInfo {
        entry_count: reader.archive().files.len(),
        total_size,
    })
}

type ParsedEntries = Vec<(Vec<String>, bool)>;

pub(in crate::backup) fn validate_entries(
    entries: &[ArchiveEntry],
    allow_empty: bool,
) -> Result<(ParsedEntries, u64), Box<dyn std::error::Error>> {
    if entries.is_empty() && !allow_empty {
        return Err("V2 存档归档为空".into());
    }
    if entries.len() > MAX_ENTRIES {
        return Err("存档归档条目数量超出限制".into());
    }
    let mut aliases = HashSet::new();
    let mut parsed = Vec::with_capacity(entries.len());
    let mut total_size = 0u64;
    for entry in entries {
        let components = parse_entry_path(&entry.name)?;
        let key = components
            .iter()
            .map(|part| part.to_lowercase())
            .collect::<Vec<_>>()
            .join("/");
        if !aliases.insert(key) {
            return Err(format!("存档归档包含重复或别名路径: {}", entry.name).into());
        }
        reject_entry_kind(entry)?;
        total_size = total_size
            .checked_add(entry.size)
            .ok_or("存档归档解压大小溢出")?;
        if total_size > MAX_SIZE {
            return Err("存档归档解压大小超出限制".into());
        }
        parsed.push((components, entry.is_directory));
    }
    validate_entry_tree(&parsed)?;
    Ok((parsed, total_size))
}

fn validate_entry_tree(parsed: &ParsedEntries) -> Result<(), Box<dyn std::error::Error>> {
    let kinds: HashMap<String, bool> = parsed
        .iter()
        .map(|(parts, directory)| (parts.join("/"), *directory))
        .collect();
    let mut names = HashMap::new();
    for (parts, _) in parsed {
        for depth in 1..=parts.len() {
            let name = parts[..depth].join("/");
            if depth < parts.len() && kinds.get(&name) == Some(&false) {
                return Err(format!("归档中的文件不能包含子条目: {name}").into());
            }
            if let Some(previous) = names.insert(name.to_lowercase(), name.clone())
                && previous != name
            {
                return Err(format!("归档包含大小写冲突的路径: {name}").into());
            }
        }
    }
    Ok(())
}

fn parse_entry_path(name: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    crate::utils::fs::validate_safe_relative_path(name)?;
    let normalized = name.replace('\\', "/");
    if normalized.ends_with('/') {
        return Err(format!("存档归档路径不是普通相对路径: {name}").into());
    }
    let mut result = Vec::new();
    for part in normalized.split('/') {
        if part.contains(':') || part.trim_end_matches([' ', '.']) != part {
            return Err(format!("存档归档路径包含盘符、尾随点或空格: {name}").into());
        }
        if is_windows_device_name(part) {
            return Err(format!("存档归档路径包含 Windows 设备名: {name}").into());
        }
        if part
            .chars()
            .any(|character| character.is_control() || "<>\"|?*".contains(character))
        {
            return Err(format!("存档归档路径包含非法字符: {name}").into());
        }
        result.push(part.to_string());
    }
    if result.len() > 256 {
        return Err("存档归档目录层级过深".into());
    }
    Ok(result)
}

fn is_windows_device_name(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM¹"
            | "COM²"
            | "COM³"
            | "LPT¹"
            | "LPT²"
            | "LPT³"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn reject_entry_kind(entry: &ArchiveEntry) -> Result<(), Box<dyn std::error::Error>> {
    if entry.is_anti_item {
        return Err(format!("存档归档包含 anti-item: {}", entry.name).into());
    }
    // 自定义解压器只创建普通文件/目录，不会还原归档中的 reparse 属性。
    if entry.has_windows_attributes && entry.windows_attributes & 0x40 != 0 {
        return Err(format!("存档归档包含特殊文件: {}", entry.name).into());
    }
    if entry.has_windows_attributes {
        let unix_type = (entry.windows_attributes >> 16) & 0xf000;
        if unix_type != 0
            && ((!entry.is_directory && unix_type != 0x8000)
                || (entry.is_directory && unix_type != 0x4000))
        {
            return Err(format!("存档归档包含 Unix 特殊文件: {}", entry.name).into());
        }
    }
    if entry.is_directory && entry.has_stream {
        return Err(format!("存档归档目录包含数据流: {}", entry.name).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::create::create_savedata_archive;
    use super::*;
    use std::path::PathBuf;

    fn temp_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "reina_snapshot_{name}_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn matches_identical_and_detects_content_and_tree_changes() {
        let root = temp_root("dir");
        let source = root.join("SaveData");
        fs::create_dir_all(source.join("empty")).unwrap();
        fs::write(source.join("slot1.dat"), b"abcd").unwrap();
        let archive = root.join("savedata_v2_1_test.7z");
        create_savedata_archive(&source, &archive).unwrap();

        let snapshot = inspect_archive_snapshot(&archive).unwrap();
        assert_eq!(snapshot.root_kind, SaveEntryKind::Directory);
        assert!(local_matches_snapshot(&source, &snapshot).unwrap());

        fs::write(source.join("slot1.dat"), b"abce").unwrap();
        assert!(!local_matches_snapshot(&source, &snapshot).unwrap());

        fs::write(source.join("slot1.dat"), b"abcd").unwrap();
        fs::remove_dir(source.join("empty")).unwrap();
        assert!(!local_matches_snapshot(&source, &snapshot).unwrap());

        fs::create_dir(source.join("empty")).unwrap();
        fs::write(source.join("extra.dat"), b"x").unwrap();
        assert!(!local_matches_snapshot(&source, &snapshot).unwrap());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn matches_single_file_snapshot() {
        let root = temp_root("file");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("save.dat");
        fs::write(&source, b"hello").unwrap();
        let archive = root.join("savedata_v2_1_file.7z");
        create_savedata_archive(&source, &archive).unwrap();

        let snapshot = inspect_archive_snapshot(&archive).unwrap();
        assert_eq!(snapshot.root_kind, SaveEntryKind::File);
        assert!(local_matches_snapshot(&source, &snapshot).unwrap());

        fs::write(&source, b"hellx").unwrap();
        assert!(!local_matches_snapshot(&source, &snapshot).unwrap());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn distinguishes_legacy_shape_and_v2_invariants() {
        let entries = [
            ArchiveEntry::new_file("save.dat"),
            ArchiveEntry::new_file("config.ini"),
            ArchiveEntry::new_file("system/settings.dat"),
        ];
        assert!(validate_entries(&entries, true).is_ok());
        assert!(validate_entries(&[], true).is_ok());
        assert!(inspect_rooted_entries(&entries).is_err());
        for name in [
            "../save",
            "/save",
            "C:/save",
            "//server/save",
            "SaveData/x:stream",
            "NUL.dat",
            "SaveData/x.",
        ] {
            assert!(validate_entries(&[ArchiveEntry::new_file(name)], true).is_err());
        }
        let mut symlink = ArchiveEntry::new_file("save.dat");
        symlink.has_windows_attributes = true;
        symlink.windows_attributes = (0o120777 << 16) | 0x8000;
        assert!(validate_entries(&[symlink], true).is_err());
        assert!(
            validate_entries(
                &[ArchiveEntry::new_file("x"), ArchiveEntry::new_file("x/y"),],
                true,
            )
            .is_err()
        );
    }
}
