/**
 * @file 文件与系统操作服务
 * @description 封装文件系统、目录打开与数据库备份/导入相关后端调用
 */

import { invoke } from "@tauri-apps/api/core";
import type { GameDirectoryScanMode, ScanResult } from "@/types";
import { BaseService } from "./base";

export interface CoverCleanupResult {
	deleted_files: number;
	freed_bytes: number;
	failed_files: number;
}

export interface BackupResult {
	success: boolean;
	path: string | null;
	message: string;
}

export interface ImportResult {
	success: boolean;
	message: string;
	backup_path: string | null;
	requires_backup_confirmation: boolean;
	restart_required: boolean;
	recovery_path: string | null;
	covers_recovery_path: string | null;
	warning: string | null;
}

export type AutoBackupTrigger = "scheduled" | "exit";

export interface AutoBackupRequest {
	trigger: AutoBackupTrigger;
	maxAutoBackups: number;
}

export interface AutoBackupResult {
	batchId: string;
	backup: BackupResult;
	warnings: string[];
}

export interface PortableModeResult {
	is_portable: boolean;
}

export type UserPathKind = "file" | "directory" | "missing" | "other";

export interface UserPathInspection {
	resolved_path: string;
	kind: UserPathKind;
}

export interface DroppedLocalPathResult {
	kind:
		| "executable"
		| "single_executable"
		| "multiple_executables"
		| "no_executable"
		| "invalid";
	path: string | null;
	directory: string | null;
}

export interface SteamLaunchTarget {
	steam_launch_id: string;
	steam_app_id?: number;
	name: string;
	localpath?: string;
	executable?: string;
}

export interface SteamLaunchTargetScanResult {
	targets: SteamLaunchTarget[];
	warnings: string[];
}

export interface SteamLaunchTargetScanOptions {
	excludeExisting?: boolean;
}

export interface BulkImportPathCandidate {
	name: string;
	path?: string;
	executables: string[];
	selected_exe?: string;
	launch_type?: "steam";
	steam_launch_id?: string;
	steam_app_id?: number;
}

export type BulkImportPathIssueCode =
	| "unsupported_path"
	| "read_failed"
	| "invalid_steam_shortcut"
	| "steam_target_not_found"
	| "already_in_library"
	| "duplicate_in_batch";

export interface BulkImportPathIssue {
	path: string;
	code: BulkImportPathIssueCode;
	message: string;
}

export interface BulkImportPathResult {
	candidates: BulkImportPathCandidate[];
	issues: BulkImportPathIssue[];
}

class FileService extends BaseService {
	async saveExportFile(blob: Blob, stem: string) {
		// 二进制直传，避免长图被序列化成大型 JSON 数组。
		return invoke<boolean>("save_export_file", await blob.arrayBuffer(), {
			headers: { "x-file-stem": stem },
		});
	}

	/** 解析用户配置路径并读取当前文件系统状态。 */
	async inspectUserPath(
		path: string,
		gameDir?: string | null,
	): Promise<UserPathInspection> {
		return this.invoke<UserPathInspection>("inspect_user_path", {
			path,
			gameDir: gameDir || undefined,
		});
	}

	/** 将绝对存档路径折叠为优先使用 `%GAMEDIR%` 或系统环境变量的表达式。 */
	async foldSavedataPath(
		path: string,
		gameDir?: string | null,
	): Promise<string> {
		return this.invoke<string>("fold_savedata_path", {
			path,
			gameDir: gameDir || undefined,
		});
	}
	/** 扫描本机可用的 Steam 启动目标。 */
	async scanSteamLaunchTargets(
		options: SteamLaunchTargetScanOptions = {},
	): Promise<SteamLaunchTargetScanResult> {
		const { excludeExisting = false } = options;
		return this.invoke<SteamLaunchTargetScanResult>(
			"scan_steam_launch_targets",
			{ excludeExisting },
		);
	}

	/** 解析单个 Steam `.url`(`.desktop`) 快捷方式并匹配本机 Steam 库。 */
	async resolveSteamShortcutFile(path: string): Promise<SteamLaunchTarget> {
		return this.invoke<SteamLaunchTarget>("resolve_steam_shortcut_file", {
			path,
		});
	}

	/** 将混合拖拽路径解析为批量导入候选，并逐项返回跳过原因。 */
	async resolveBulkImportPaths(paths: string[]): Promise<BulkImportPathResult> {
		return this.invoke<BulkImportPathResult>("resolve_bulk_import_paths", {
			paths,
		});
	}

	/**
	 * 扫描目录下的游戏文件夹
	 */
	async scanDirectoryForGames(
		path: string,
		maxDepth: number,
		scanMode: GameDirectoryScanMode,
		scanExecutables: boolean,
	): Promise<ScanResult[]> {
		return this.invoke<ScanResult[]>("scan_directory_for_games", {
			path,
			maxDepth,
			scanMode,
			scanExecutables,
		});
	}

	/**
	 * 打开目录
	 */
	async openDirectory(dirPath: string): Promise<void> {
		return this.invoke<void>("open_directory", { dirPath });
	}

	/**
	 * 解析拖拽路径，避免前端 fs scope 限制
	 */
	async resolveDroppedLocalPath(
		droppedPath: string,
	): Promise<DroppedLocalPathResult> {
		return this.invoke<DroppedLocalPathResult>("resolve_dropped_local_path", {
			droppedPath,
		});
	}

	/**
	 * 判断当前是否为便携模式
	 */
	async isPortableMode(): Promise<PortableModeResult> {
		return this.invoke<PortableModeResult>("is_portable_mode");
	}

	/**
	 * 复制文件
	 */
	async copyFile(src: string, dst: string): Promise<void> {
		return this.invoke<void>("copy_file", { src, dst });
	}

	/**
	 * 删除文件
	 */
	async deleteFile(filePath: string): Promise<void> {
		return this.invoke<void>("delete_file", { filePath });
	}

	/**
	 * 从剪贴板导入图片到临时文件
	 */
	async importClipboardImageToTemp(gameId: number): Promise<string> {
		return this.invoke<string>("import_clipboard_image_to_temp", { gameId });
	}

	async cleanUnusedCovers(): Promise<CoverCleanupResult> {
		return this.invoke<CoverCleanupResult>("clean_unused_covers");
	}

	async backupDatabase(): Promise<BackupResult> {
		return this.invoke<BackupResult>("backup_database");
	}

	async openDatabaseBackupFolder(): Promise<void> {
		return this.invoke<void>("open_database_backup_folder");
	}

	async createAutoBackup(
		request: AutoBackupRequest,
	): Promise<AutoBackupResult> {
		return this.invoke<AutoBackupResult>("create_auto_backup", { request });
	}

	/**
	 * 导入数据库
	 */
	async importDatabase(
		sourcePath: string,
		allowBackupFailure = false,
	): Promise<ImportResult> {
		return this.invoke<ImportResult>("import_database", {
			sourcePath,
			allowBackupFailure,
		});
	}
}

export const fileService = new FileService();
