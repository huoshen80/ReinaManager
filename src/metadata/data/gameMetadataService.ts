import { metadataService } from "@/services/invoke/metadataService";
import type { GameMetadataDraft, SourceType } from "@/types";
import { AppError } from "@/utils/errors";
import {
	assertSourceAvailable,
	DEFAULT_METADATA_SEARCH_LIMIT,
	type MetadataRequestContext,
	type SourceIdMap,
} from "../sourceAdapter";
import {
	getCandidateSourceRecord,
	type SourceCandidate,
} from "../sourceCandidate";
import {
	getRuntimeSourceAdapter,
	MIXED_SOURCE_KEYS,
	REGISTERED_SOURCE_KEYS,
} from "../sourceRegistry";
import type {
	MetadataFetchResult,
	MixedSourceCandidates,
	MixedSourceEnabled,
	MixedSourceSelection,
} from "./metadata";

function candidate(
	draft: GameMetadataDraft & { id_type: SourceType },
): SourceCandidate {
	const source = draft.id_type;
	const record = getCandidateSourceRecord(draft, source);
	if (!record?.data) throw new Error(`Missing ${source} candidate data`);
	return {
		source,
		externalId: record.external_id,
		display: getRuntimeSourceAdapter(source).toDisplayFields(record.data),
		draft,
	};
}

/** 会话固定本轮界面选择，在线获取和资料组合统一交给后端。 */
export class GameMetadataSession {
	private readonly context: MetadataRequestContext;
	constructor(context: MetadataRequestContext) {
		this.context = context;
	}

	private get sources() {
		return this.context.mixedEnabledSources ?? [];
	}

	/** 按会话偏好保留来源身份，供导入流程在增强前去重；此时不做最终数据清洗。 */
	filterSingleSourceDraft(
		draft: GameMetadataDraft,
		origin: SourceType,
	): GameMetadataDraft {
		return {
			...draft,
			sources: draft.sources.filter(
				(record) =>
					record.source === origin || this.sources.includes(record.source),
			),
		};
	}

	async completeSingleSource(
		draft: GameMetadataDraft,
		origin: SourceType,
		options: { expand?: boolean } = {},
	): Promise<MetadataFetchResult> {
		assertSourceAvailable(origin);
		const { data, failed_sources } = await metadataService.resolve(
			{
				action: "expand",
				drafts: [
					{
						id_type: origin,
						sources: draft.sources,
						tag_origins: draft.tag_origins,
					},
				],
				sources: this.sources,
				expand:
					options.expand !== false &&
					!!this.context.autoExpandSources?.includes(origin),
			},
			this.context.signal,
		);
		return {
			data: { ...data, custom_data: draft.custom_data },
			failedSources: failed_sources,
		};
	}

	async searchByName({
		query,
		source,
		limit = DEFAULT_METADATA_SEARCH_LIMIT,
	}: {
		query: string;
		source: SourceType;
		limit?: number;
	}) {
		assertSourceAvailable(source);
		const result = await metadataService.resolve(
			{ action: "search", query, sources: [source], limit },
			this.context.signal,
		);
		return result.drafts.map(candidate);
	}

	async searchBestMatchResult({
		query,
		source,
		expand,
	}: {
		query: string;
		source: SourceType;
		expand?: boolean;
	}): Promise<MetadataFetchResult | null> {
		if (
			source === "dlsite" &&
			getRuntimeSourceAdapter(source).validateId(query.trim())
		) {
			return this.completeSingleSource(
				await this.getGameByIdDraft(query, source),
				source,
				{ expand },
			);
		}
		const [first] = await this.searchByName({ query, source, limit: 1 });
		return first ? this.select([first], false, expand) : null;
	}

	async searchMixedSourceCandidates({
		query,
		mixedEnabledSources = this.sources,
	}: {
		query: string;
		mixedEnabledSources?: readonly SourceType[];
	}) {
		const result = await metadataService.resolve(
			{
				action: "search",
				query,
				sources: MIXED_SOURCE_KEYS.filter((source) =>
					mixedEnabledSources.includes(source),
				),
				limit: DEFAULT_METADATA_SEARCH_LIMIT,
			},
			this.context.signal,
		);
		const candidates = Object.fromEntries(
			REGISTERED_SOURCE_KEYS.map((source) => [source, [] as SourceCandidate[]]),
		) as MixedSourceCandidates;
		for (const draft of result.drafts)
			candidates[draft.id_type].push(candidate(draft));
		return { candidates, failedSources: result.failed_sources };
	}

	async getGameByIdResult(id: string, source: SourceType) {
		assertSourceAvailable(source);
		const { data, failed_sources } = await metadataService.resolve(
			{
				action: "get",
				id,
				source,
				sources: this.sources,
				expand: !!this.context.autoExpandSources?.includes(source),
			},
			this.context.signal,
		);
		return { data, failedSources: failed_sources };
	}

	/** 库补全与云端导入需要在增强之前按主源及关联身份判重。 */
	async getGameByIdDraft(
		id: string,
		source: SourceType,
		options?: { referencesOnly?: boolean },
	) {
		assertSourceAvailable(source);
		const fetch = (tokens: MetadataRequestContext) =>
			metadataService.get(
				source,
				id,
				{
					signal: this.context.signal,
					referencesOnly: options?.referencesOnly,
					nextmoeUserId: tokens.nextmoeUserId,
				},
				source === "kun"
					? tokens.nextmoeToken
					: source === "bgm"
						? tokens.bgmToken
						: source === "hikarinagi"
							? tokens.hikarinagiToken
							: undefined,
			);
		const draft = await (this.context.authenticateSource?.(source, fetch) ??
			fetch(this.context));
		return this.filterSingleSourceDraft(draft, source);
	}

	private async select(
		selected: SourceCandidate[],
		mixed: boolean,
		expand = true,
	): Promise<MetadataFetchResult> {
		const first = selected[0];
		if (!first)
			throw new AppError({
				code: "metadata_not_found",
				message: "No metadata candidate selected",
			});
		for (const item of selected) assertSourceAvailable(item.source);
		const autoExpand =
			!mixed && !!this.context.autoExpandSources?.includes(first.source);
		const { data, failed_sources } = await metadataService.resolve(
			{
				action: "select",
				mixed,
				drafts: selected.map((item) => item.draft),
				sources: mixed ? selected.map((item) => item.source) : this.sources,
				expand: autoExpand && expand,
				// 批量判重后还要用原始标签来源完成增强。
				finalize: !autoExpand || expand,
			},
			this.context.signal,
		);
		return { data, failedSources: failed_sources };
	}

	resolveSourceCandidateSelection({
		candidate,
	}: {
		candidate: SourceCandidate;
	}) {
		return this.select([candidate], false);
	}

	async resolveMixedSourceSelection({
		selection,
		enabled,
		failedSources = [],
	}: {
		selection: MixedSourceSelection;
		enabled: MixedSourceEnabled;
		failedSources?: SourceType[];
	}) {
		const selected = MIXED_SOURCE_KEYS.flatMap((source) => {
			const item = selection[source];
			return enabled[source] && item ? [item] : [];
		});
		const result = await this.select(selected, true);
		return {
			...result,
			mixedRequest: true,
			failedSources: [...new Set([...failedSources, ...result.failedSources])],
		};
	}

	async getGameByIds({
		sourceIds,
		enabledSources = MIXED_SOURCE_KEYS,
	}: {
		sourceIds?: SourceIdMap;
		enabledSources?: readonly SourceType[];
	}): Promise<MetadataFetchResult> {
		const ids: SourceIdMap = {};
		for (const source of MIXED_SOURCE_KEYS) {
			const id = sourceIds?.[source]?.trim();
			if (id && enabledSources.includes(source)) ids[source] = id;
		}
		if (!Object.keys(ids).length)
			throw new AppError({
				code: "invalid_game_id",
				message: "At least one metadata source id is required",
			});
		const { data, failed_sources } = await metadataService.resolve(
			{ action: "ids", ids },
			this.context.signal,
		);
		return { data, failedSources: failed_sources, mixedRequest: true };
	}
}
