import { metadataService } from "@/services/invoke/metadataService";
import type { NetworkRequestContext } from "../sourceAdapter";

export function fetchYmByName(
	name: string,
	limit = 8,
	context: NetworkRequestContext = {},
) {
	return metadataService.search("ymgal", name, context, limit);
}

export function fetchYmById(id: string, context: NetworkRequestContext = {}) {
	return metadataService.get("ymgal", id, context);
}
