import type { DlsiteData } from "@/types";
import { normalizeDlsiteId } from "../api/dlsite";
import type { MetadataSourceAdapter } from "../sourceAdapter";
import type { SourceDisplayFields } from "../sourceCandidate";

export const dlsiteAdapter: MetadataSourceAdapter<DlsiteData> = {
	key: "dlsite",
	label: "DLsite",
	iconUrl: "https://www.dlsite.com/images/web/common/favicon.ico",
	validateId: (id) => Boolean(normalizeDlsiteId(id)),
	getExternalUrl: (id) => {
		const normalizedId = normalizeDlsiteId(id) ?? id;
		const section = normalizedId.startsWith("VJ") ? "pro" : "maniax";
		return `https://www.dlsite.com/${section}/work/=/product_id/${normalizedId}.html?locale=ja`;
	},
	toDisplayFields: (data): SourceDisplayFields => ({
		image: data.image,
		name: data.name,
		summary: data.summary,
		tags: data.tags ?? [],
		developer: data.developer,
		nsfw: data.nsfw,
		date: data.date,
	}),
};
