import type { NetworkRequestContext } from "@/metadata/sourceAdapter";
import { metadataService } from "@/services/invoke/metadataService";
import type { GameMetadataDraft, HikarinagiData, SourceType } from "@/types";
import type { SourceDisplayFields } from "../sourceCandidate";
import {
	createSourceCandidate,
	getCandidateSourceData,
	getCandidateSourceId,
	mergeCandidateDetailData,
	type SourceCandidate,
} from "../sourceCandidate";

export const HIKARINAGI_ASSOCIATED_SOURCE_KEYS = [
	"bgm",
	"vndb",
] as const satisfies readonly SourceType[];

export interface HikarinagiMediaAsset {
	height: number;
	id: number;
	src: string;
	width: number;
}

export interface HikarinagiUserProfile {
	avatar?: HikarinagiMediaAsset | null;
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
	cover?: {
		height?: number;
		id?: number;
		nsfw?: boolean;
		src?: string;
		width?: number;
	} | null;
	id: number;
	is_spoiler?: boolean;
	rate?: number | null;
	rate_content?: string;
	status?: HikarinagiStatus;
	title?: string | null;
	work_type?: "GALGAME" | "LIGHT_NOVEL" | "MANGA";
}

export interface HikarinagiRatePage {
	items: HikarinagiRate[];
	meta: {
		page: number;
		page_size: number;
		total_pages: number;
		total_items: number;
	};
}

export interface HikarinagiRateUpdatePayload {
	is_spoiler?: boolean;
	status_private?: boolean;
	rate?: number | null;
	rate_content?: string;
	time_to_finish_minutes?: number;
	status?: HikarinagiStatus;
}

export function fetchHikarinagiById(
	id: string,
	token?: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.get("hikarinagi", id, context, token);
}

export async function fetchHikarinagiByName(
	name: string,
	token?: string,
	limit = 8,
	context: NetworkRequestContext = {},
): Promise<SourceCandidate<HikarinagiData>[]> {
	const results = await metadataService.search(
		"hikarinagi",
		name,
		context,
		limit,
		token,
	);
	return results.map((draft) => {
		const data = getCandidateSourceData<HikarinagiData>(draft, "hikarinagi");
		if (!data) throw new Error("Missing Hikarinagi search data");
		return createSourceCandidate({
			source: "hikarinagi",
			externalId: getCandidateSourceId(draft, "hikarinagi"),
			data,
			display: {
				image: data.image,
				name: data.name,
				developer: data.developer,
				date: data.date,
			},
		});
	});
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
		aliases: data.aliases ?? [],
		nsfw: data.nsfw,
		date: data.date,
	};
}

export function mergeHikarinagiSearchCandidate(
	candidate: SourceCandidate<HikarinagiData>,
	details: GameMetadataDraft,
) {
	return mergeCandidateDetailData(candidate, details);
}
