import type { HikarinagiData } from "@/types";
import {
	getHikarinagiDataDisplayFields,
	HIKARINAGI_ASSOCIATED_SOURCE_KEYS,
} from "../api/hikarinagi";
import type { MetadataSourceAdapter } from "../sourceAdapter";

export const hikarinagiAdapter: MetadataSourceAdapter<HikarinagiData> = {
	key: "hikarinagi",
	label: "Hikarinagi",
	iconUrl: "https://www.hikarinagi.org/brand/hikarinagi-icon.webp",
	associatedSourceKeys: HIKARINAGI_ASSOCIATED_SOURCE_KEYS,
	supportsSteamLookup: true,
	validateId: (id) => /^\d+$/.test(id),
	getExternalUrl: (id) => `https://www.hikarinagi.org/galgames/${id}`,
	toDisplayFields: getHikarinagiDataDisplayFields,
};
