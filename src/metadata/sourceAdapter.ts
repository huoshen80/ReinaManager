import type { SourceType } from "@/types";
import { AppError } from "@/utils/errors";
import { isDeprecatedSource } from "./constants";
import type { SourceDisplayFields } from "./sourceCandidate";

export type SourceIdMap = Partial<Record<SourceType, string>>;

export interface NetworkRequestContext {
	signal?: AbortSignal;
}

export interface MetadataAuthTokens {
	bgmToken?: string;
	hikarinagiToken?: string;
	nextmoeToken?: string;
	nextmoeUserId?: string;
}

export const DEFAULT_METADATA_SEARCH_LIMIT = 8;

export function createDeprecatedSourceError(source: SourceType): AppError {
	return new AppError({
		code: "deprecated_source",
		message: `Metadata source ${source} is deprecated`,
		context: { source },
	});
}

export function assertSourceAvailable(source: SourceType): void {
	if (isDeprecatedSource(source)) {
		throw createDeprecatedSourceError(source);
	}
}

export interface MetadataRequestContext
	extends NetworkRequestContext,
		MetadataAuthTokens {
	autoExpandSources?: readonly SourceType[];
	mixedEnabledSources?: readonly SourceType[];
	authenticateSource?: <T>(
		source: SourceType,
		task: (tokens: MetadataAuthTokens) => Promise<T>,
	) => Promise<T>;
}

export interface MetadataSourceAdapter<TData = unknown> {
	key: SourceType;
	label: string;
	iconUrl: string;
	/** 可由详情提供的关联身份，不保证每个作品都有；未声明时仍可补全已有 ID。 */
	associatedSourceKeys?: readonly SourceType[];
	supportsSteamLookup?: boolean;
	validateId: (id: string) => boolean;
	getExternalUrl(id: string): string;
	toDisplayFields(data: TData): SourceDisplayFields;
}
