import type { NetworkRequestContext } from "@/metadata/sourceAdapter";
import { metadataService } from "@/services/invoke/metadataService";
import type { HikarinagiData, SourceType } from "@/types";
import type { SourceDisplayFields } from "../sourceCandidate";
export const HIKARINAGI_ASSOCIATED_SOURCE_KEYS = [
	"bgm",
	"vndb",
] as const satisfies readonly SourceType[];

export interface HikarinagiUserProfile {
	avatar?: { url: string } | null;
	id: number;
	name: string;
}

export type HikarinagiStatus =
	| "GOING"
	| "COMPLETED"
	| "ON_HOLD"
	| "DROPPED"
	| "PLAN";

export interface HikarinagiRate {
	status: HikarinagiStatus | null;
	score: number | null;
	review: { text: string; spoiler: boolean } | null;
}

export interface HikarinagiRatePage {
	items: {
		work: {
			id: number;
			title: { original: string; chinese: string | null };
			cover: { url: string } | null;
		};
		record: HikarinagiRate;
	}[];
	meta: {
		page: number;
		page_size: number;
		total_pages: number;
		total_items: number;
	};
}

export interface HikarinagiRateUpdatePayload {
	review?: HikarinagiRate["review"];
	status_private?: boolean;
	score?: number | null;
	time_to_finish_minutes?: number;
	status?: HikarinagiStatus;
}

export function fetchHikarinagiCurrentUserProfile(
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<HikarinagiUserProfile>(
		"hikarinagi",
		"profile",
		{},
		context,
		token,
	);
}

export function fetchHikarinagiGameRate(
	id: string,
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<HikarinagiRate | null>(
		"hikarinagi",
		"work_rate",
		{ id },
		context,
		token,
	);
}

export function fetchHikarinagiRatesPage(
	token: string,
	params: { page: number; pageSize: number },
	context: NetworkRequestContext = {},
) {
	return metadataService.account<HikarinagiRatePage>(
		"hikarinagi",
		"rates_page",
		{ page: params.page, page_size: params.pageSize },
		context,
		token,
	);
}

export function updateHikarinagiGameRate(
	id: string,
	payload: HikarinagiRateUpdatePayload,
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<boolean>(
		"hikarinagi",
		"update_work_rate",
		{ id, payload },
		context,
		token,
	);
}

export function getHikarinagiDataDisplayFields(
	data: HikarinagiData,
): SourceDisplayFields {
	return {
		image: data.image,
		name: data.name,
		name_cn: data.name_cn,
		summary: data.summary,
		tags: data.tags ?? [],
		score: data.score ?? undefined,
		developer: data.developer,
		all_titles: data.all_titles ?? [],
		aliases: data.aliases ?? [],
		nsfw: data.nsfw,
		date: data.date,
	};
}
