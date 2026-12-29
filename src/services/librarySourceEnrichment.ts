import { getDisplayGameData } from "@/metadata/data/dataTransform";
import {
	GameMetadataSession,
	mixedCandidatesFromDrafts,
} from "@/metadata/data/gameMetadataService";
import {
	getGameIdentityKeys,
	type MixedSourceEnabled,
	type MixedSourceSelection,
} from "@/metadata/data/metadata";
import { candidateSourcesToGameSources } from "@/metadata/sourceCandidate";
import { getSourceRecordMap } from "@/metadata/sourceRecord";
import { getRuntimeSourceAdapter } from "@/metadata/sourceRegistry";
import i18n from "@/providers/i18n";
import { gameService, type UserSettings } from "@/services/invoke";
import { getMetadataRequestContext } from "@/services/requestContext";
import type {
	FullGameData,
	GameMetadataDraft,
	SourceCandidateRecord,
	SourceType,
	UpdateGameParams,
} from "@/types";
import { isSourceType } from "@/types";
import { isAbortError } from "@/utils/async";
import { getUserErrorMessage } from "@/utils/errors";
import { getGameDisplayName } from "@/utils/game";

const providers = ["hikarinagi", "kun"] as const;
const identities = ["bgm", "vndb"] as const;
type LookupMatches = Partial<Record<(typeof providers)[number], string[]>>;
type CandidateDraft = GameMetadataDraft & { id_type: SourceType };

export interface LibraryEnrichmentItem {
	game: FullGameData;
	name: string;
	draft: GameMetadataDraft;
	failedSources: SourceType[];
	ambiguousSources: SourceType[];
	conflicts: string[];
	associationConflicts: string[];
	error?: string;
	completed?: boolean;
}

export function enrichmentSources(
	sources: readonly SourceType[],
	settings: UserSettings,
) {
	return sources.filter(
		(source) =>
			(source !== "bgm" || settings.bgm_auth?.access_token) &&
			(source !== "hikarinagi" || settings.hikarinagi_auth?.access_token),
	);
}

function lookupId(game: FullGameData, source: (typeof identities)[number]) {
	const id = game.sources
		.find((record) => record.source === source)
		?.external_id?.toLowerCase();
	if (!id || !getRuntimeSourceAdapter(source).validateId(id)) return;
	const number = source === "vndb" ? id.slice(1) : id;
	if (
		!number.startsWith("0") &&
		number.length <= 20 &&
		BigInt(number) <= 18_446_744_073_709_551_615n
	)
		return id;
}

export function canEnrichGame(
	game: FullGameData,
	enabled: readonly SourceType[],
) {
	const records = getSourceRecordMap(game);
	const available = new Set<SourceType>();
	for (const [source, record] of records) {
		const adapter = getRuntimeSourceAdapter(source);
		if (!record.external_id || !adapter.validateId(record.external_id))
			continue;
		available.add(source);
		for (const target of adapter.associatedSourceKeys ?? [])
			available.add(target);
	}
	if (identities.some((source) => lookupId(game, source))) {
		for (const source of providers) available.add(source);
	}
	return enabled.some(
		(source) => available.has(source) && records.get(source)?.data == null,
	);
}

export function createLibraryEnrichmentItems(
	games: FullGameData[],
	enabledSources: readonly SourceType[],
): LibraryEnrichmentItem[] {
	const items = games
		.filter((game) => canEnrichGame(game, enabledSources))
		.map(
			(game): LibraryEnrichmentItem => ({
				game,
				name: getGameDisplayName(getDisplayGameData(game)),
				draft: {
					sources: game.sources.flatMap(({ source, external_id, data }) =>
						isSourceType(source) &&
						enabledSources.includes(source) &&
						data == null &&
						external_id &&
						getRuntimeSourceAdapter(source).validateId(external_id)
							? [{ source, external_id, data }]
							: [],
					),
				},
				failedSources: [],
				ambiguousSources: [],
				conflicts: [],
				associationConflicts: [],
			}),
		);
	return checkLibraryEnrichmentConflicts(items, games);
}

function idConflict(source: SourceType, old: string, next: string) {
	return i18n.t(
		"libraryEnrichment.idConflict",
		"{{source}} 的 ID 不一致（{{old}} 与 {{next}}）",
		{
			source: getRuntimeSourceAdapter(source).label,
			old,
			next,
		},
	);
}

/** 只补缺失来源或已有 ID 的空资料，不刷新旧资料，也不写入运行配置。 */
export function buildLibraryEnrichmentUpdate(
	item: LibraryEnrichmentItem,
	game: FullGameData,
): UpdateGameParams {
	const additions = item.draft.sources.filter((record) => {
		const existing = game.sources.find((old) => old.source === record.source);
		return (
			!existing ||
			(existing.data == null &&
				record.data != null &&
				(!existing.external_id || existing.external_id === record.external_id))
		);
	});
	// 已有多份完整资料时保留用户选择的显示源，仅有 ID 的记录不计入。
	const switchToMixed =
		game.sources.filter((record) => record.data != null).length === 1 &&
		additions.some((record) => record.data != null);
	return {
		upsert_sources: candidateSourcesToGameSources(additions),
		tag_origins: item.draft.tag_origins,
		tag_refs: item.draft.tag_refs,
		...(switchToMixed ? { id_type: "mixed" } : {}),
	};
}

/** 同时索引库内身份与本轮草稿；排除自身，避免第一项自动占用身份。 */
export function checkLibraryEnrichmentConflicts(
	items: LibraryEnrichmentItem[],
	games: FullGameData[],
): LibraryEnrichmentItem[] {
	const library = new Map(games.map((game) => [game.id, game]));
	const names = new Map<number, string>(
		items.map((item) => [item.game.id, item.name]),
	);
	for (const game of games)
		names.set(game.id, getGameDisplayName(getDisplayGameData(game)));
	const owners = new Map<string, Set<number>>();
	const register = (id: number, payload: FullGameData | GameMetadataDraft) => {
		for (const identity of getGameIdentityKeys(payload)) {
			const key = identity.toLowerCase();
			const members = owners.get(key) ?? new Set<number>();
			members.add(id);
			owners.set(key, members);
		}
	};
	for (const game of games) register(game.id, game);
	for (const item of items) register(item.game.id, item.draft);
	return items.map((item) => {
		const game = library.get(item.game.id);
		const conflicts = [...item.associationConflicts];
		if (
			!game ||
			game.id_type !== item.game.id_type ||
			item.game.sources.some((before) => {
				const current = game?.sources.find(
					(record) => record.source === before.source,
				);
				return (
					before.external_id !== current?.external_id ||
					(before.data != null && current?.data == null)
				);
			})
		) {
			conflicts.push(
				i18n.t(
					"libraryEnrichment.changed",
					"游戏已删除或来源已更改，请关闭后重新打开。",
				),
			);
		}
		for (const record of [...item.game.sources, ...item.draft.sources]) {
			if (!isSourceType(record.source) || !record.external_id) continue;
			const existing = game?.sources.find(
				(old) => old.source === record.source,
			);
			const source = getRuntimeSourceAdapter(record.source).label;
			if (
				existing?.external_id &&
				existing.external_id !== record.external_id
			) {
				conflicts.push(
					idConflict(record.source, existing.external_id, record.external_id),
				);
			}
			const others = [
				...(owners.get(
					`${record.source}:${record.external_id.toLowerCase()}`,
				) ?? []),
			].filter((id) => id !== item.game.id);
			if (others.length)
				conflicts.push(
					i18n.t(
						"libraryEnrichment.libraryConflict",
						"{{source}} · {{id}} 与 {{games}} 关联冲突",
						{
							source,
							id: record.external_id,
							games: others.map((id) => names.get(id)).join("、"),
						},
					),
				);
		}
		return { ...item, conflicts: [...new Set(conflicts)] };
	});
}

/** 两个已知 ID 都命中时只取交集；空结果与请求失败不能混用。 */
async function lookupMissingProviders(
	items: LibraryEnrichmentItem[],
	enabled: readonly SourceType[],
	session: GameMetadataSession,
) {
	const matches = new Map<LibraryEnrichmentItem, LookupMatches>();
	for (const item of items) matches.set(item, {});
	for (const target of providers) {
		if (!enabled.includes(target)) continue;
		const missing = items.filter(
			(item) =>
				![...item.game.sources, ...item.draft.sources].some(
					(record) =>
						record.source === target &&
						(record.data != null || record.external_id),
				),
		);
		for (const source of identities) {
			const requests = missing.flatMap((item) => {
				const id = lookupId(item.game, source);
				return id ? [{ item, id }] : [];
			});
			if (!requests.length) continue;
			let results: Record<string, string[]>;
			try {
				results = await session.lookupIds(
					target,
					source,
					requests.map((r) => r.id),
				);
			} catch (error) {
				if (isAbortError(error)) throw error;
				for (const { item } of requests) markFailed(item, target);
				continue;
			}
			for (const { item, id } of requests) {
				const ids = results[id];
				const found = matches.get(item);
				if (!ids?.length || !found) continue;
				const previous = found[target];
				found[target] = previous
					? previous.filter((value) => ids.includes(value))
					: ids;
				if (!found[target].length && previous) {
					item.associationConflicts.push(
						idConflict(target, previous.join(" / "), ids.join(" / ")),
					);
				}
			}
		}
	}
	return matches;
}

function markFailed(item: LibraryEnrichmentItem, source: SourceType) {
	if (!item.failedSources.includes(source)) item.failedSources.push(source);
}

function addRecord(
	item: LibraryEnrichmentItem,
	record: SourceCandidateRecord,
	enabled: readonly SourceType[],
) {
	const index = item.draft.sources.findIndex(
		(old) => old.source === record.source,
	);
	const saved = item.game.sources.find((old) => old.source === record.source);
	const id = saved?.external_id || item.draft.sources[index]?.external_id;
	// 未启用的来源也参与已有身份校验，但不能新增记录。
	if (
		id &&
		record.source === "vndb" &&
		id.toLowerCase() === record.external_id.toLowerCase()
	) {
		record = { ...record, external_id: id };
	}
	if (id && record.external_id !== id) {
		item.associationConflicts.push(
			idConflict(record.source, id, record.external_id),
		);
	} else if (saved?.data == null && enabled.includes(record.source)) {
		if (index < 0) item.draft.sources.push(record);
		else if (record.data != null) item.draft.sources[index] = record;
	}
}

function addProvider(
	item: LibraryEnrichmentItem,
	draft: GameMetadataDraft,
	enabled: readonly SourceType[],
) {
	for (const record of draft.sources) addRecord(item, record, enabled);
	if (draft.tag_origins?.length) {
		item.draft.tag_origins = draft.tag_origins;
		item.draft.tag_refs = draft.sources.filter((record) => record.data == null);
	}
}

async function discoverAssociations(
	item: LibraryEnrichmentItem,
	lookup: LookupMatches,
	enabled: readonly SourceType[],
	session: GameMetadataSession,
	candidates?: CandidateDraft[],
) {
	const saved = getSourceRecordMap(item.game);
	for (const source of providers) {
		if (
			item.draft.sources.some(
				(record) => record.source === source && record.data != null,
			)
		)
			continue;
		const original = saved.get(source);
		const adapter = getRuntimeSourceAdapter(source);
		const id = original?.external_id;
		const ids = id && adapter.validateId(id) ? [id] : (lookup[source] ?? []);
		if (!ids.length) continue;
		const missing = adapter.associatedSourceKeys?.some(
			(target) =>
				enabled.includes(target) &&
				!saved.get(target)?.external_id &&
				saved.get(target)?.data == null &&
				!item.draft.sources.some((record) => record.source === target),
		);
		const fetchData = enabled.includes(source) && original?.data == null;
		if (!fetchData && !missing) continue;
		// 有歧义的来源只在单个游戏确认时获取详情，不从未选定的作品继续扩展。
		const needsChoice = ids.length > 1 || item.failedSources.includes(source);
		if (ids.length > 1) item.ambiguousSources.push(source);
		if (needsChoice && !candidates) continue;
		for (const externalId of ids) {
			try {
				const draft = await session.getGameByIdDraft(externalId, source, {
					referencesOnly: source === "kun" && !fetchData,
					keepAllReferences: true,
				});
				if (fetchData) candidates?.push({ ...draft, id_type: source });
				if (!needsChoice) addProvider(item, draft, enabled);
			} catch (error) {
				if (isAbortError(error)) throw error;
				markFailed(item, source);
			}
		}
	}
}

export async function prepareLibraryEnrichment(
	items: LibraryEnrichmentItem[],
	selected: ReadonlySet<number>,
	enabled: readonly SourceType[],
	signal: AbortSignal,
	onProgress: (
		stage: "primary" | "expansion",
		completed: number,
		total: number,
	) => void,
	candidates?: CandidateDraft[],
): Promise<LibraryEnrichmentItem[]> {
	const session = new GameMetadataSession({
		...getMetadataRequestContext({ signal }),
		mixedEnabledSources: enabled,
	});
	let next = items.map(
		(item): LibraryEnrichmentItem =>
			selected.has(item.game.id)
				? {
						...item,
						draft: {
							...item.draft,
							sources: item.draft.sources.filter((record) =>
								enabled.includes(record.source),
							),
						},
						completed: false,
						error: undefined,
						associationConflicts: [],
						failedSources: [],
						ambiguousSources: [],
					}
				: item,
	);
	const targets = next.filter((item) => selected.has(item.game.id));
	onProgress("primary", 0, targets.length);
	const matches = await lookupMissingProviders(targets, enabled, session);
	for (const [index, item] of targets.entries()) {
		if (signal.aborted) break;
		try {
			await discoverAssociations(
				item,
				matches.get(item) ?? {},
				enabled,
				session,
				candidates,
			);
		} catch (error) {
			// 用户取消时保留本轮进度，账号切换等其它中断仍须终止整次请求。
			if (signal.aborted && isAbortError(error)) break;
			throw error;
		}
		onProgress("primary", index + 1, targets.length);
	}
	const library = await gameService.getAllGames();
	next = checkLibraryEnrichmentConflicts(next, library);
	if (signal.aborted) return next;
	const expandable = next.filter(
		(item) => selected.has(item.game.id) && !item.conflicts.length,
	);
	onProgress("expansion", 0, expandable.length);
	for (const [index, item] of expandable.entries()) {
		if (signal.aborted) break;
		// 每个关联来源独立补缺，避免一个来源限流时丢弃其他已成功的详情。
		const pending = item.draft.sources.filter(
			(record) =>
				record.data == null && !item.failedSources.includes(record.source),
		);
		const results = await Promise.allSettled(
			pending.map(({ source, external_id }) =>
				session.getGameByIdResult(external_id, source, false),
			),
		);
		if (signal.aborted) break;
		for (const [i, result] of results.entries()) {
			const { source } = pending[i];
			if (result.status === "rejected") {
				if (isAbortError(result.reason)) throw result.reason;
				markFailed(item, source);
				item.error ??= getUserErrorMessage(
					result.reason,
					i18n.t.bind(i18n),
					i18n.t("errors.unknownError", "未知错误"),
				);
				continue;
			}
			for (const record of result.value.data.sources)
				if (record.source === source) addRecord(item, record, enabled);
		}
		item.completed = true;
		onProgress("expansion", index + 1, expandable.length);
	}
	return checkLibraryEnrichmentConflicts(next, library);
}

export async function prepareGameEnrichment(
	game: FullGameData,
	signal: AbortSignal,
	enabled: readonly SourceType[],
) {
	const items = createLibraryEnrichmentItems([game], enabled);
	if (!items.length) return;
	const drafts: CandidateDraft[] = [];
	const [item] = await prepareLibraryEnrichment(
		items,
		new Set([game.id]),
		enabled,
		signal,
		() => {},
		drafts,
	);
	signal.throwIfAborted();
	for (const record of item.draft.sources) {
		if (
			record.data != null &&
			!drafts.some((draft) => draft.id_type === record.source)
		)
			drafts.push({ id_type: record.source, sources: [record] });
	}
	return { item, candidates: mixedCandidatesFromDrafts(drafts) };
}

export function selectGameEnrichment(
	item: LibraryEnrichmentItem,
	selection: MixedSourceSelection,
	enabled: MixedSourceEnabled,
	enabledSources: readonly SourceType[],
): LibraryEnrichmentItem {
	const selected: LibraryEnrichmentItem = {
		...item,
		draft: { sources: [] },
		associationConflicts: [...item.associationConflicts],
	};
	for (const candidate of Object.values(selection)) {
		if (!candidate || !enabled[candidate.source]) continue;
		addProvider(selected, candidate.draft, enabledSources);
	}
	// 确认弹窗只写入选中的完整来源，关联 ID 不能补回未勾选的卡片。
	selected.draft.sources = selected.draft.sources.filter(
		(record) => record.data != null,
	);
	return selected;
}

export async function applyLibraryEnrichment(items: LibraryEnrichmentItem[]) {
	const games = await gameService.getAllGames();
	const checked = checkLibraryEnrichmentConflicts(items, games);
	const byId = new Map(games.map((game) => [game.id, game]));
	const updates: Array<[number, UpdateGameParams]> = [];
	for (const item of checked) {
		const game = byId.get(item.game.id);
		if (!game || item.conflicts.length || !item.completed) continue;
		const payload = buildLibraryEnrichmentUpdate(item, game);
		item.game = game;
		if (payload.upsert_sources?.some((record) => record.data != null))
			updates.push([game.id, payload]);
	}
	return {
		items: checked,
		games: updates.length ? await gameService.updateBatch(updates) : [],
	};
}
