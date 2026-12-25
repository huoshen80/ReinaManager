/** 游戏、收藏和会话 ID 在 IPC、缓存与 URL 中统一为规范 UUIDv7 字符串。 */
export type GameId = string;
export type CollectionId = string;
export type SessionId = string;
export type TaskId = number;

/** 拒绝旧整数、截断 UUID 和其他版本，避免产生重复缓存键。 */
export function parseEntityId(value: unknown): string | null {
	if (
		typeof value !== "string" ||
		!/^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(
			value,
		)
	)
		return null;
	return value.toLowerCase();
}
