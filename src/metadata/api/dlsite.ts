const dlsiteIdRegex = /\b(?:RJ|RE|VJ)\d{4,}\b/i;

export function normalizeDlsiteId(raw: string): string | undefined {
	const match = raw.trim().match(dlsiteIdRegex);
	return match?.[0]?.toUpperCase();
}
