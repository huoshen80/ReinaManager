import { metadataService } from "@/services/invoke/metadataService";
import type { NetworkRequestContext } from "../sourceAdapter";

const dlsiteIdRegex = /\b(?:RJ|RE|VJ)\d{4,}\b/i;

export function normalizeDlsiteId(raw: string): string | undefined {
	const match = raw.trim().match(dlsiteIdRegex);
	return match?.[0]?.toUpperCase();
}

export function fetchDlsiteByName(
	name: string,
	limit = 8,
	context: NetworkRequestContext = {},
) {
	return metadataService.search("dlsite", name, context, limit);
}

export function fetchDlsiteById(
	id: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.get("dlsite", id, context);
}
