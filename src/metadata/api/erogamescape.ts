const erogamescapeGameQueryRegex = /(?:\?|&|#|\/)game=(\d+)/i;

function normalizeNumericId(value: string): string | undefined {
	const trimmed = value.trim();
	if (!/^\d+$/.test(trimmed)) return undefined;
	const normalized = trimmed.replace(/^0+/, "");
	return normalized || undefined;
}

export function normalizeErogameScapeId(raw: string): string | undefined {
	const value = raw.trim();
	if (!value) return undefined;

	const queryMatch = value.match(erogamescapeGameQueryRegex);
	if (queryMatch?.[1]) {
		return normalizeNumericId(queryMatch[1]);
	}

	try {
		const parsedUrl = new URL(value);
		const gameId = parsedUrl.searchParams.get("game");
		if (gameId) return normalizeNumericId(gameId);
	} catch {
		// 非 URL 输入继续按纯数字处理。
	}

	return normalizeNumericId(value);
}
