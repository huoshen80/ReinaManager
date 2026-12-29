import type { KunData } from "@/types";
import { NEXTMOE_ASSOCIATED_SOURCE_KEYS } from "../api/nextmoe";
import type { MetadataSourceAdapter } from "../sourceAdapter";
import type { SourceDisplayFields } from "../sourceCandidate";

export const kunAdapter: MetadataSourceAdapter<KunData> = {
	key: "kun",
	label: "Kungal",
	iconUrl: "https://www.kungal.com/favicon.ico",
	associatedSourceKeys: NEXTMOE_ASSOCIATED_SOURCE_KEYS,
	supportsSteamLookup: true,
	validateId: (id) => /^\d+$/.test(id),
	getExternalUrl: (id) => `https://www.kungal.com/galgame/${id}`,
	toDisplayFields: (data): SourceDisplayFields => ({
		image: data.image,
		name: data.name,
		name_cn: data.name_cn,
		summary: data.summary,
		tags: data.tags ?? [],
		developer: data.developer,
		score: data.score,
		average_hours: data.average_hours,
		all_titles: data.all_titles ?? [],
		aliases: data.aliases ?? [],
		nsfw: data.nsfw,
		date: data.date,
	}),
};
