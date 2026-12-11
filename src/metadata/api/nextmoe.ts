import { metadataService } from "@/services/invoke/metadataService";
import type { GameMetadataDraft, KunData, SourceType } from "@/types";
import type {
	NextmoeList,
	NextmoePlayState,
	NextmoeRatingInput,
	NextmoeUserWork,
	NextmoeWorkState,
} from "@/types/nextmoe";
import type { NetworkRequestContext, SourceIdMap } from "../sourceAdapter";
import { getCandidateSourceData } from "../sourceCandidate";

export interface NextmoeRequestContext extends NetworkRequestContext {
	nextmoeUserId?: string;
}

export interface NextmoeUserProfile {
	sub: string;
	name?: string | null;
	picture?: string | null;
}

export function fetchNextmoeCurrentUserProfile(
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<NextmoeUserProfile>(
		"kun",
		"profile",
		{},
		context,
		token,
	);
}

export const NEXTMOE_ASSOCIATED_SOURCE_KEYS = [
	"bgm",
	"vndb",
	"dlsite",
	"erogamescape",
] as const satisfies readonly SourceType[];

// 标签来源只在本次获取和清洗中使用，避免把多源原始结构泄漏到入库模型。
const nativeTagOrigins = new WeakMap<
	KunData,
	NonNullable<NativeNextmoeDraft["tag_origins"]>
>();
const draftRefOrigins = new WeakMap<KunData, SourceIdMap>();

function uniqueNames(names: Array<string | null | undefined>): string[] {
	return [
		...new Set(names.map((name) => name?.trim()).filter(Boolean)),
	] as string[];
}

/** 只移除已采用来源的转译标签，保留未采用及未知来源的标签。 */
export function cleanNextmoeTags(
	data: KunData,
	adoptedIds: SourceIdMap,
): KunData {
	const tags = nativeTagOrigins.get(data);
	if (!tags) return data;
	const refs = draftRefOrigins.get(data) ?? {};
	const replaced = new Set(
		(Object.keys(adoptedIds) as SourceType[]).filter(
			(source) => !refs[source] || refs[source] === adoptedIds[source],
		),
	);
	const retained = tags.filter(
		(tag) => !tag.source || !replaced.has(tag.source),
	);
	const cleaned = {
		...data,
		tags: uniqueNames(retained.map((tag) => tag.name)),
	};
	nativeTagOrigins.set(cleaned, retained);
	draftRefOrigins.set(cleaned, refs);
	return cleaned;
}

interface NativeNextmoeDraft extends GameMetadataDraft {
	tag_origins?: { source: SourceType | null; name: string }[];
}

function restoreNextmoeTagOrigins(
	draft: NativeNextmoeDraft,
): GameMetadataDraft {
	const { tag_origins: origins, ...data } = draft;
	const sourceData = getCandidateSourceData<KunData>(data, "kun");
	if (sourceData && origins?.length) {
		nativeTagOrigins.set(sourceData, origins);
		draftRefOrigins.set(
			sourceData,
			Object.fromEntries(
				data.sources
					.filter((record) => record.source !== "kun")
					.map((record) => [record.source, record.external_id]),
			),
		);
	}
	return data;
}

export async function fetchNextmoeById(
	id: string,
	token?: string,
	spoilerLevel = 0,
	context: NextmoeRequestContext = {},
	referencesOnly = false,
): Promise<GameMetadataDraft> {
	return restoreNextmoeTagOrigins(
		await metadataService.get(
			"kun",
			id,
			{ ...context, spoilerLevel, referencesOnly },
			token,
		),
	);
}

export async function fetchNextmoeByName(
	name: string,
	token?: string,
	limit = 8,
	context: NextmoeRequestContext = {},
): Promise<GameMetadataDraft[]> {
	const drafts = await metadataService.search(
		"kun",
		name,
		context,
		limit,
		token,
	);
	return drafts.map(restoreNextmoeTagOrigins);
}

/** 收藏列表仅取预览，用户采用条目时仍需补全详情。 */
export async function fetchNextmoeWorkPreviews(
	ids: readonly string[],
	token: string,
	context: NextmoeRequestContext = {},
): Promise<GameMetadataDraft[]> {
	const drafts = await metadataService.batch("kun", ids, context, token);
	return drafts.map(restoreNextmoeTagOrigins);
}

export function fetchNextmoeUserWorksPage(
	token: string,
	cursor?: string,
	context: NextmoeRequestContext = {},
) {
	return metadataService.account<NextmoeList<NextmoeUserWork>>(
		"kun",
		"works_page",
		{ cursor },
		context,
		token,
	);
}

export function fetchNextmoeWorkStates(
	ids: readonly string[],
	token: string,
	context: NextmoeRequestContext = {},
) {
	return metadataService.account<NextmoeWorkState[]>(
		"kun",
		"work_states",
		{ ids },
		context,
		token,
	);
}

export function fetchNextmoeWorkState(
	id: string,
	token: string,
	context: NextmoeRequestContext = {},
) {
	return metadataService.account<NextmoeWorkState | null>(
		"kun",
		"work_state",
		{ id },
		context,
		token,
	);
}

export function updateNextmoeWorkState(
	id: string,
	state: NextmoePlayState,
	token: string,
	context: NextmoeRequestContext = {},
) {
	return metadataService.account<boolean>(
		"kun",
		"update_work_state",
		{ id, state },
		context,
		token,
	);
}

export function updateNextmoePlaytime(
	id: string,
	minutes: number,
	token: string,
	context: NextmoeRequestContext = {},
) {
	return metadataService.account<boolean>(
		"kun",
		"update_playtime",
		{ id, minutes },
		context,
		token,
	);
}

export function updateNextmoeUserRating(
	id: string,
	rating: NextmoeRatingInput,
	token: string,
	context: NextmoeRequestContext = {},
) {
	return metadataService.account<boolean>(
		"kun",
		"update_rating",
		{ id, ...rating },
		context,
		token,
	);
}
