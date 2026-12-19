import type { BgmData } from "@/types";
import type { MetadataSourceAdapter } from "../sourceAdapter";
import type { SourceDisplayFields } from "../sourceCandidate";

export const bgmAdapter: MetadataSourceAdapter<BgmData> = {
	key: "bgm",
	label: "Bangumi",
	iconUrl: "https://bgm.tv/img/favicon.ico",
	validateId: (id) => /^\d+$/.test(id),
	getExternalUrl: (id) => `https://bgm.tv/subject/${id}`,
	toDisplayFields: (data): SourceDisplayFields => ({
		image: data.image,
		name: data.name,
		name_cn: data.name_cn,
		summary: data.summary,
		tags: data.tags ?? [],
		rank: data.rank,
		score: data.score,
		developer: data.developer,
		aliases: data.aliases ?? [],
		nsfw: data.nsfw,
		date: data.date,
	}),
};
