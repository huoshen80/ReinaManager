import { handleFolder, handleSaveDataFile } from "@/services/fs/fileDialog";
import { setLastSyncedBackupId } from "@/services/fs/savedataSyncState";
import {
	type BackupInfo,
	fileService,
	savedataService,
} from "@/services/invoke";

export async function pickFoldedSaveDataDirectory(
	gameDir?: string | null,
): Promise<string | null> {
	const selected = await handleFolder(gameDir ?? "");
	return selected ? fileService.foldSavedataPath(selected, gameDir) : null;
}

export async function pickFoldedSaveDataFile(
	gameDir?: string | null,
): Promise<string | null> {
	const selected = await handleSaveDataFile(gameDir ?? "");
	return selected ? fileService.foldSavedataPath(selected, gameDir) : null;
}

export async function createGameSavedataBackup(
	gameId: number,
	saveDataPath: string,
): Promise<BackupInfo> {
	try {
		const info = await savedataService.createBackup(gameId, saveDataPath);
		setLastSyncedBackupId(gameId, info.backup_id);
		return info;
	} catch (error) {
		console.error("创建游戏存档备份失败:", error);
		throw error;
	}
}

export async function openGameBackupFolder(gameId: number): Promise<void> {
	await savedataService.openBackupFolder(gameId);
}

export async function openGameSaveDataFolder(
	saveDataPath: string,
	gameDir?: string | null,
): Promise<void> {
	if (!saveDataPath) {
		throw new Error("存档路径不能为空");
	}
	await savedataService.openLocation(saveDataPath, gameDir);
}

export async function openDatabaseBackupFolder(): Promise<void> {
	await fileService.openDatabaseBackupFolder();
}
