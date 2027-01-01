/**
 * @file 存档备份服务
 * @description 封装所有存档备份相关的后端调用
 */

import type { SavedataRecord } from "@/types";
import { BaseService } from "./base";

/** 备份信息 */
export interface BackupInfo {
	backup_id: number;
	folder_name: string;
	backup_time: number;
	file_size: number;
	backup_path: string;
	skipped: boolean;
}

/** 恢复存档的结果。路径可能是当前路径，也可能是按备份原名恢复的并存路径。 */
export interface RestoreBackupResult {
	restored_path: string;
	replaced_existing: boolean;
	restored_to_alternate: boolean;
	pre_restore_backup_created: boolean;
	cleanup_warning: string | null;
}

export type SavedataBackupDeleteStatus =
	| "deleted"
	| "missing_file"
	| "file_inaccessible";

export interface SavedataBackupDeleteResult {
	status: SavedataBackupDeleteStatus;
	message: string | null;
}

export type PreLaunchSavedataCheckStatus =
	| "ok"
	| "local_missing"
	| "local_older"
	| "unsynced_diff";

export interface PreLaunchSavedataCheckResult {
	status: PreLaunchSavedataCheckStatus;
	backup_id: number | null;
	backup_file: string | null;
	backup_time: number | null;
	backup_content_mtime: number | null;
	local_mtime: number | null;
}

export interface SavedataCandidate {
	path: string;
	resolved_path: string;
	score: number;
	changed_file_count: number;
	latest_mtime: number;
	sample_files: string[];
	match_source: "engine_match" | "session_write";
}

class SavedataService extends BaseService {
	/**
	 * 创建存档备份
	 * @param gameId 游戏ID
	 * @param sourcePath 存档文件或文件夹路径
	 */
	async createBackup(gameId: number, sourcePath: string): Promise<BackupInfo> {
		return this.invoke<BackupInfo>("create_savedata_backup", {
			gameId,
			sourcePath,
		});
	}

	/**
	 * 删除备份文件和数据库记录（二合一）
	 * @param backupId 备份记录ID
	 */
	async deleteBackup(backupId: number): Promise<SavedataBackupDeleteResult> {
		return this.invoke<SavedataBackupDeleteResult>("delete_savedata_backup", {
			backupId,
		});
	}

	/**
	 * 仅清除备份数据库记录。文件路径始终由后端根据备份 ID 读取和确认。
	 */
	async deleteBackupRecord(backupId: number): Promise<void> {
		return this.invoke<void>("delete_savedata_backup_record", { backupId });
	}

	/**
	 * 恢复存档备份
	 * @param backupId 备份记录 ID
	 * @param targetPath 目标恢复路径
	 */
	async restoreBackup(
		backupId: number,
		targetPath: string,
	): Promise<RestoreBackupResult> {
		return this.invoke<RestoreBackupResult>("restore_savedata_backup", {
			backupId,
			targetPath,
		});
	}

	async openBackupFolder(gameId: number): Promise<void> {
		return this.invoke<void>("open_savedata_backup_folder", { gameId });
	}

	/** 打开存档位置；文件打开其父目录，目录打开自身。 */
	async openLocation(savePath: string, gameDir?: string | null): Promise<void> {
		return this.invoke<void>("open_savedata_location", {
			savePath,
			gameDir: gameDir || undefined,
		});
	}

	/**
	 * 获取指定游戏的备份数量
	 */
	async getSavedataCount(gameId: number): Promise<number> {
		return this.invoke<number>("get_savedata_count", { gameId });
	}

	/**
	 * 获取指定游戏的所有备份记录
	 */
	async getSavedataRecords(gameId: number): Promise<SavedataRecord[]> {
		return this.invoke<SavedataRecord[]>("get_savedata_records", { gameId });
	}

	async checkBeforeLaunch(
		gameId: number,
		lastSyncedBackupId?: number | null,
	): Promise<PreLaunchSavedataCheckResult> {
		return this.invoke<PreLaunchSavedataCheckResult>(
			"check_savedata_before_launch",
			{
				gameId,
				lastSyncedBackupId: lastSyncedBackupId ?? undefined,
			},
		);
	}

	async scanCandidates(
		gameId: number,
		sessionStartTime: number,
	): Promise<SavedataCandidate[]> {
		return this.invoke<SavedataCandidate[]>("scan_savedata_candidates", {
			gameId,
			sessionStartTime,
		});
	}
}

// 导出单例
export const savedataService = new SavedataService();
