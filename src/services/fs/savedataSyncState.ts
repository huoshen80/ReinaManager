const STORAGE_KEY = "reina_savedata_last_synced_v1";

function readMap(): Record<string, number> {
	try {
		const raw = window.localStorage.getItem(STORAGE_KEY);
		if (!raw) return {};
		const parsed: unknown = JSON.parse(raw);
		if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
			return {};
		}
		const map: Record<string, number> = {};
		for (const [key, value] of Object.entries(parsed)) {
			if (typeof value === "number" && Number.isInteger(value) && value > 0) {
				map[key] = value;
			}
		}
		return map;
	} catch {
		return {};
	}
}

export function getLastSyncedBackupId(gameId: number): number | null {
	return readMap()[String(gameId)] ?? null;
}

export function setLastSyncedBackupId(gameId: number, backupId: number): void {
	if (!Number.isInteger(backupId) || backupId <= 0) return;
	try {
		const map = readMap();
		map[String(gameId)] = backupId;
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify(map));
	} catch {
		// 忽略 localStorage 不可用或配额异常，不阻断主流程
	}
}
