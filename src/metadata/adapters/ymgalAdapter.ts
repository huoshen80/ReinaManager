import type { YmgalData } from "@/types";
import type { MetadataSourceAdapter } from "../sourceAdapter";
import type { SourceDisplayFields } from "../sourceCandidate";

export const ymgalAdapter: MetadataSourceAdapter<YmgalData> = {
	key: "ymgal",
	label: "YMGal",
	iconUrl: "https://www.ymgal.games/favicon.ico",
	validateId: (id) => /^(ga)?\d+$/i.test(id),
	getExternalUrl: (id) => `https://www.ymgal.games/ga${id}`,
	toDisplayFields: (data): SourceDisplayFields => ({
		image: data.image,
		name: data.name,
		name_cn: data.name_cn,
		summary: data.summary,
		developer: data.developer,
		aliases: data.aliases ?? [],
		nsfw: data.nsfw,
		date: data.date,
	}),
};
