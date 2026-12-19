import { metadataService } from "@/services/invoke/metadataService";
import type { GameMetadataDraft, SourceType } from "@/types";
import type {
	NextmoeList,
	NextmoePlayState,
	NextmoeRatingInput,
	NextmoeUserWork,
	NextmoeWorkState,
} from "@/types/nextmoe";
import type { NetworkRequestContext } from "../sourceAdapter";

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

/** 收藏列表仅取预览，用户采用条目时仍需补全详情。 */
export async function fetchNextmoeWorkPreviews(
	ids: readonly string[],
	token: string,
	context: NextmoeRequestContext = {},
): Promise<GameMetadataDraft[]> {
	return metadataService.batch("kun", ids, context, token);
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
