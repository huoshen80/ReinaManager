import type { ErogameScapeData } from "@/types";
import { normalizeErogameScapeId } from "../api/erogamescape";
import type { MetadataSourceAdapter } from "../sourceAdapter";
import type { SourceDisplayFields } from "../sourceCandidate";

export const erogamescapeAdapter: MetadataSourceAdapter<ErogameScapeData> = {
	key: "erogamescape",
	label: "ErogameScape",
	iconUrl: "https://erogamescape.org/favicon.ico",
	validateId: (id) => Boolean(normalizeErogameScapeId(id)),
	getExternalUrl: (id) => {
		const normalizedId = normalizeErogameScapeId(id) ?? id;
		return `https://erogamescape.org/~ap2/ero/toukei_kaiseki/game.php?game=${normalizedId}`;
	},
	toDisplayFields: (data): SourceDisplayFields => ({
		image: data.image,
		name: data.name,
		tags: data.tags ?? [],
		score: data.score ?? undefined,
		developer: data.developer,
		nsfw: data.nsfw,
		date: data.date,
	}),
};
