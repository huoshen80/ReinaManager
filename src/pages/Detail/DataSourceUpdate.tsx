import AddLinkIcon from "@mui/icons-material/AddLink";
import SearchIcon from "@mui/icons-material/Search";
import SwapHorizIcon from "@mui/icons-material/SwapHoriz";
import UpdateIcon from "@mui/icons-material/Update";
import {
	Alert,
	Box,
	Button,
	CircularProgress,
	FormControl,
	InputLabel,
	MenuItem,
	Select,
	type SelectChangeEvent,
	TextField,
	ToggleButton,
	ToggleButtonGroup,
} from "@mui/material";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import GameSelectDialog from "@/components/AddModal/GameSelectDialog";
import MixedSourceConfirmDialog from "@/components/AddModal/MixedSourceConfirmDialog";
import { useMetadataSearchFlow } from "@/hooks/features/games/useMetadataSearchFlow";
import { useApplyLibraryEnrichment } from "@/hooks/queries/useGames";
import { useAllSettings } from "@/hooks/queries/useSettings";
import {
	getRuntimeSourceAdapter,
	isDeprecatedSource,
	REGISTERED_SOURCE_KEYS,
} from "@/metadata";
import {
	fetchMetadataForUpdate,
	type MetadataFetchResult,
	type MixedSourceEnabled,
	type MixedSourceSelection,
} from "@/metadata/data/metadata";
import { getSourceIdFromDisplay } from "@/metadata/sourceRecord";
import { snackbar } from "@/providers/snackBar";
import {
	canEnrichGame,
	enrichmentSources,
	isLegacyKun,
	prepareGameEnrichment,
	selectGameEnrichment,
} from "@/services/librarySourceEnrichment";
import { isBgmAuthExpiredError } from "@/services/oauth/bgmAuthSession";
import { isHikarinagiAuthExpiredError } from "@/services/oauth/hikarinagiAuthSession";
import { createMetadataSession } from "@/services/requestContext";
import { useStore } from "@/store/appStore";
import type {
	apiSourceType,
	FullGameData,
	GameData,
	SourceType,
} from "@/types";
import { isSourceType } from "@/types";
import { getUserErrorMessage } from "@/utils/errors";
import { getGameDisplayName } from "@/utils/game";

interface DataSourceUpdateProps {
	selectedGame: GameData;
	rawGame?: FullGameData;
	profileDirty: boolean;
	sourceAvailability: Record<SourceType, boolean>;
	onDataFetched: (result: MetadataFetchResult) => Promise<void>;
	onDirectDataUpdate: (result: MetadataFetchResult) => Promise<void>;
	onSourceSwitch: (idType: string) => Promise<void>;
	disabled?: boolean;
}

type SourceIdState = Record<SourceType, string>;

function getSourceIdState(game: GameData): SourceIdState {
	return Object.fromEntries(
		REGISTERED_SOURCE_KEYS.map((source) => {
			return [source, getSourceIdFromDisplay(game, source) || ""];
		}),
	) as SourceIdState;
}

/**
 * DataSourceUpdate 组件
 * 负责从外部数据源更新游戏信息，已知缺少重复游戏检测
 */
export const DataSourceUpdate: React.FC<DataSourceUpdateProps> = ({
	selectedGame,
	rawGame,
	profileDirty,
	sourceAvailability,
	onDataFetched,
	onDirectDataUpdate,
	onSourceSwitch,
	disabled = false,
}) => {
	const { t } = useTranslation();
	const selectedGameDisplayName = getGameDisplayName(selectedGame);

	// 数据源更新相关状态
	const [sourceIds, setSourceIds] = useState<SourceIdState>(() =>
		getSourceIdState(selectedGame),
	);
	const [idType, setIdType] = useState<string>(selectedGame.id_type || "");
	const [searchName, setSearchName] = useState<string>(
		() => selectedGameDisplayName,
	);
	const [isLoading, setIsLoading] = useState(false);
	const [isSwitching, setIsSwitching] = useState(false);
	const { mixedEnabledSources, dataSourceUpdateMode, setDataSourceUpdateMode } =
		useStore(
			useShallow((s) => ({
				mixedEnabledSources: s.mixedEnabledSources,
				dataSourceUpdateMode: s.dataSourceUpdateMode,
				setDataSourceUpdateMode: s.setDataSourceUpdateMode,
			})),
		);
	const showMixedInputs = idType === "mixed";
	const isSearchMode = dataSourceUpdateMode === "search";
	const isSourceDeprecated = isDeprecatedSource(idType);
	const hasUnboundKunData =
		sourceAvailability.kun && !getSourceIdFromDisplay(selectedGame, "kun");
	const searchSource: apiSourceType | null =
		idType === "mixed" || (isSourceType(idType) && !isSourceDeprecated)
			? idType
			: null;
	const metadataSearchFlow = useMetadataSearchFlow({
		mixedEnabledSources,
		t,
		onResolved: onDirectDataUpdate,
		onError: (message) => snackbar.error(message),
	});
	const settings = useAllSettings();
	const apply = useApplyLibraryEnrichment();
	const [lookup, setLookup] = useState<AbortController>();
	const [enrichment, setEnrichment] =
		useState<Awaited<ReturnType<typeof prepareGameEnrichment>>>();
	const enabledSources = settings.data
		? enrichmentSources(mixedEnabledSources, settings.data)
		: [];
	const mixed = metadataSearchFlow.mixedCandidateState;
	const failedSources = enrichment?.item.failedSources ?? mixed.failedSources;
	const isBusy =
		isLoading ||
		isSwitching ||
		metadataSearchFlow.isSearching ||
		!!lookup ||
		apply.isPending ||
		disabled;
	const isMixedSourceEnabled = (source: SourceType) =>
		!isDeprecatedSource(source) && mixedEnabledSources.includes(source);
	const sourceInputs = REGISTERED_SOURCE_KEYS.map((source) => {
		const adapter = getRuntimeSourceAdapter(source);
		return {
			source,
			label: `${adapter.label} ID`,
			value: sourceIds[source],
			setValue: (value: string) =>
				setSourceIds((prev) => ({ ...prev, [source]: value })),
		};
	});
	const selectableSources = REGISTERED_SOURCE_KEYS.filter((source) =>
		Boolean(
			!isDeprecatedSource(source) ||
				getSourceIdFromDisplay(selectedGame, source) ||
				source === idType,
		),
	);
	const hasEnabledMixedSourceId = sourceInputs.some(
		({ source, value }) => isMixedSourceEnabled(source) && Boolean(value),
	);
	const hasManualSourceId =
		idType === "mixed"
			? hasEnabledMixedSourceId
			: !isSourceDeprecated &&
				isSourceType(idType) &&
				Boolean(sourceIds[idType]);

	const hasSelectedSourceData = (source: SourceType) => {
		return sourceAvailability[source];
	};

	const canSwitchSource = () => {
		if (
			!idType ||
			idType === selectedGame.id_type ||
			idType === "custom" ||
			idType === "Whitecloud" ||
			idType === "Playnite"
		) {
			return false;
		}
		if (idType === "mixed") {
			return mixedEnabledSources.some((source) =>
				hasSelectedSourceData(source),
			);
		}
		if (isSourceType(idType)) {
			return hasSelectedSourceData(idType);
		}
		return false;
	};

	useEffect(() => {
		setSourceIds(getSourceIdState(selectedGame));
		setIdType(selectedGame.id_type || "");
	}, [selectedGame]);

	useEffect(() => {
		setSearchName(selectedGameDisplayName);
	}, [selectedGameDisplayName]);

	useEffect(() => {
		if (profileDirty) lookup?.abort();
		return () => lookup?.abort();
	}, [lookup, profileDirty]);

	const handleEnrich = async () => {
		if (lookup) return lookup.abort();
		if (!rawGame) return;
		const controller = new AbortController();
		setLookup(controller);
		try {
			const result = await prepareGameEnrichment(
				rawGame,
				controller.signal,
				enabledSources,
			);
			if (controller.signal.aborted) return;
			const item = result?.item;
			if (item?.conflicts.length) {
				snackbar.warning(item.conflicts.join("；"));
			} else if (
				result &&
				Object.values(result.candidates).some((items) => items.length)
			) {
				setEnrichment(result);
			} else if (item?.error) {
				snackbar.warning(item.error);
			} else if (item?.failedSources.length) {
				snackbar.warning(
					t(
						"libraryEnrichment.failedSources",
						"获取失败：{{sources}}，可重新获取。",
						{
							sources: item.failedSources
								.map((source) => getRuntimeSourceAdapter(source).label)
								.join(" / "),
						},
					),
				);
			} else {
				snackbar.info(t("libraryEnrichment.noMatch", "未找到可补全的数据源"));
			}
		} catch (error) {
			if (
				!controller.signal.aborted &&
				!isBgmAuthExpiredError(error) &&
				!isHikarinagiAuthExpiredError(error)
			)
				snackbar.error(getUserErrorMessage(error, t));
		} finally {
			setLookup(undefined);
		}
	};

	const confirmSelection = async (
		selection: MixedSourceSelection,
		enabled: MixedSourceEnabled,
	) => {
		if (!enrichment)
			return metadataSearchFlow.confirmMixedSelection(selection, enabled);
		try {
			const selected = selectGameEnrichment(
				enrichment.item,
				selection,
				enabled,
				enabledSources,
			);
			const result = await apply.mutateAsync([selected]);
			if (result.items[0].conflicts.length) {
				snackbar.warning(result.items[0].conflicts.join("；"));
				return;
			}
			setEnrichment(undefined);
			if (result.games.length)
				snackbar.success(
					t("pages.Detail.Edit.updateSuccess", "游戏信息已更新"),
				);
			else snackbar.info(t("libraryEnrichment.unchanged", "无需补全"));
		} catch (error) {
			snackbar.error(getUserErrorMessage(error, t));
		}
	};

	// 获取 ID 对应数据，由结果决定直接更新或进入预览。
	const handleFetchByIds = async () => {
		if (isSourceDeprecated) return;
		if (idType === "custom") {
			snackbar.error(
				t(
					"pages.Detail.DataSourceUpdate.customModeWarning",
					"自定义模式无法从数据源更新。",
				),
			);
			return;
		}

		try {
			setIsLoading(true);
			const result = await fetchMetadataForUpdate({
				selectedGame,
				idType,
				sourceIds,
				enabledSources: idType === "mixed" ? mixedEnabledSources : undefined,
				session: createMetadataSession(),
			});
			await onDataFetched(result);
		} catch (error) {
			if (isBgmAuthExpiredError(error) || isHikarinagiAuthExpiredError(error)) {
				return;
			}
			snackbar.error(getUserErrorMessage(error, t));
		} finally {
			setIsLoading(false);
		}
	};

	// 处理数据源选择变更
	const handleIdTypeChange = (event: SelectChangeEvent) => {
		setIdType(event.target.value);
	};

	const handleSearchByName = async () => {
		const query = searchName.trim();
		if (!query || !searchSource) {
			return;
		}

		await metadataSearchFlow.searchMetadata({
			query,
			source: searchSource,
		});
	};

	const handleSwitchSource = async () => {
		if (!canSwitchSource()) {
			snackbar.error(
				t(
					"pages.Detail.DataSourceUpdate.sourceSwitchUnavailable",
					"当前游戏没有该数据源的本地数据，无法仅切换显示源。",
				),
			);
			return;
		}

		try {
			setIsSwitching(true);
			await onSourceSwitch(idType);
		} catch (error) {
			snackbar.error(getUserErrorMessage(error, t));
		} finally {
			setIsSwitching(false);
		}
	};

	return (
		<Box className="flex flex-col gap-8">
			{/* ID 类型选择框 */}
			<Box className="grid grid-cols-2 gap-2 sm:grid-cols-[1fr_auto_auto]">
				<FormControl
					fullWidth
					disabled={isBusy}
					className="col-span-2 sm:col-span-1"
				>
					<InputLabel id="id-type-label">
						{t("pages.Detail.DataSourceUpdate.dataSource", "数据源")}
					</InputLabel>
					<Select
						labelId="id-type-label"
						value={idType}
						onChange={handleIdTypeChange}
						label={t("pages.Detail.DataSourceUpdate.dataSource", "数据源")}
						size="small"
					>
						<MenuItem value="mixed">Mixed</MenuItem>
						{selectableSources.map((source) => {
							const adapter = getRuntimeSourceAdapter(source);
							return (
								<MenuItem key={source} value={source}>
									{isDeprecatedSource(source)
										? t(
												"metadata.deprecatedSourceLabel",
												"{{source}}（已废弃）",
												{
													source: adapter.label,
												},
											)
										: adapter.label}
								</MenuItem>
							);
						})}
						{idType === "custom" ? (
							<MenuItem value="custom" disabled>
								Custom
							</MenuItem>
						) : null}
						{idType === "Whitecloud" || idType === "Playnite" ? (
							<MenuItem value={idType} disabled>
								{idType}
							</MenuItem>
						) : null}
					</Select>
				</FormControl>
				<Button
					variant="outlined"
					color="primary"
					fullWidth
					disabled={!canSwitchSource() || isBusy}
					onClick={handleSwitchSource}
					startIcon={
						isSwitching ? (
							<CircularProgress size={20} color="inherit" />
						) : (
							<SwapHorizIcon />
						)
					}
				>
					{isSwitching
						? t("pages.Detail.DataSourceUpdate.switchingSource", "正在切换...")
						: t(
								"pages.Detail.DataSourceUpdate.switchDisplaySource",
								"切换显示源",
							)}
				</Button>
				<Button
					variant="outlined"
					disabled={
						!lookup &&
						(isBusy ||
							profileDirty ||
							!rawGame ||
							!canEnrichGame(rawGame, enabledSources))
					}
					onClick={handleEnrich}
					startIcon={
						lookup ? (
							<CircularProgress size={20} color="inherit" />
						) : (
							<AddLinkIcon />
						)
					}
				>
					{lookup
						? t("libraryEnrichment.cancel", "取消任务")
						: t("libraryEnrichment.single", "补全数据源")}
				</Button>
			</Box>

			{profileDirty && (
				<Alert severity="info">
					{t(
						"libraryEnrichment.saveProfileFirst",
						"请先保存游戏资料，再补全数据源。",
					)}
				</Alert>
			)}
			{isSourceDeprecated && (
				<Alert severity="info">
					{t(
						"errors.deprecatedSource",
						"该数据源已废弃，已有数据仍可查看，但不能再搜索或更新。请选择其他可用数据源。",
					)}
				</Alert>
			)}
			{hasUnboundKunData && (
				<Alert severity="info">
					{t(
						"pages.Detail.DataSourceUpdate.unboundKunData",
						"Kungal 数据源已升级，旧 ID 已解绑，已有数据仍可查看。通过名称搜索或新版 ID 更新后，旧数据将被替换或移除。",
					)}
				</Alert>
			)}

			<ToggleButtonGroup
				exclusive
				size="small"
				value={dataSourceUpdateMode}
				onChange={(_, value) => {
					if (value) {
						setDataSourceUpdateMode(value);
					}
				}}
				disabled={isBusy}
				sx={{
					width: "100%",
					"& .MuiToggleButton-root": { flex: 1 },
				}}
			>
				<ToggleButton value="search">
					{t("pages.Detail.DataSourceUpdate.searchMode", "名称搜索")}
				</ToggleButton>
				<ToggleButton value="manualId">
					{t("pages.Detail.DataSourceUpdate.manualIdMode", "手动 ID")}
				</ToggleButton>
			</ToggleButtonGroup>

			{isSearchMode ? (
				<Box className="grid grid-cols-1 gap-2 sm:grid-cols-[1fr_auto]">
					<TextField
						label={t("pages.Detail.DataSourceUpdate.searchName", "搜索名称")}
						variant="outlined"
						fullWidth
						size="small"
						value={searchName}
						onChange={(e) => setSearchName(e.target.value)}
						onKeyDown={(event) => {
							if (
								event.key === "Enter" &&
								!event.nativeEvent.isComposing &&
								searchName.trim() &&
								searchSource &&
								!isBusy
							) {
								handleSearchByName();
							}
						}}
						disabled={isBusy || isSourceDeprecated}
					/>
					<Button
						variant="contained"
						color="primary"
						fullWidth
						disabled={!searchName.trim() || !searchSource || isBusy}
						onClick={handleSearchByName}
						startIcon={
							metadataSearchFlow.isSearching ? (
								<CircularProgress size={20} color="inherit" />
							) : (
								<SearchIcon />
							)
						}
					>
						{metadataSearchFlow.isSearching
							? t("pages.Detail.DataSourceUpdate.searching", "正在搜索...")
							: t("pages.Detail.DataSourceUpdate.search", "搜索")}
					</Button>
				</Box>
			) : (
				<>
					{sourceInputs.map(({ source, label, value, setValue }) =>
						idType === source ||
						(showMixedInputs && isMixedSourceEnabled(source)) ? (
							<TextField
								key={source}
								label={label}
								variant="outlined"
								fullWidth
								value={value}
								slotProps={{
									input: {
										readOnly: isDeprecatedSource(source),
									},
								}}
								onChange={(e) => setValue(e.target.value)}
								disabled={isBusy}
								required={idType === source}
							/>
						) : null,
					)}

					<Button
						variant="contained"
						color="primary"
						fullWidth
						disabled={idType === "custom" || isBusy || !hasManualSourceId}
						onClick={handleFetchByIds}
						startIcon={
							isLoading ? (
								<CircularProgress size={20} color="inherit" />
							) : (
								<UpdateIcon />
							)
						}
					>
						{isLoading
							? t("pages.Detail.DataSourceUpdate.loading", "正在获取...")
							: t(
									"pages.Detail.DataSourceUpdate.updateFromSource",
									"从数据源更新数据",
								)}
					</Button>
				</>
			)}

			<GameSelectDialog
				open={metadataSearchFlow.searchResultState.open}
				onClose={metadataSearchFlow.closeSearchResult}
				sourceCandidates={metadataSearchFlow.searchResultState.results}
				onSelectCandidate={metadataSearchFlow.selectGame}
				loading={metadataSearchFlow.isSearching}
				title={t(
					"pages.Detail.DataSourceUpdate.selectAndUpdateGame",
					"选择并更新游戏",
				)}
				apiSource={metadataSearchFlow.searchResultState.apiSource}
			/>
			{(enrichment || mixed.open) && (
				<MixedSourceConfirmDialog
					open
					onClose={
						enrichment
							? () => setEnrichment(undefined)
							: metadataSearchFlow.closeMixedCandidates
					}
					candidates={enrichment?.candidates ?? mixed.candidates}
					warningMessage={[
						enrichment?.candidates.kun?.length &&
						enrichment.item.game.sources.some(isLegacyKun)
							? t(
									"libraryEnrichment.replaceKun",
									"勾选 Kungal 并确认后，将用最新的 Kungal 元数据替换旧版数据。",
								)
							: undefined,
						enrichment?.item.skippedConflicts.join("\n"),
						enrichment?.item.error ??
							(failedSources.length > 0
								? t(
										"components.AlertBox.metadataFetchFailed",
										"{{sources}} 获取失败，将保留其已有数据。下方为本次成功获取的结果。",
										{
											sources: failedSources
												.map((source) => getRuntimeSourceAdapter(source).label)
												.join(" / "),
										},
									)
								: undefined),
					]
						.filter(Boolean)
						.join("\n")}
					onConfirm={confirmSelection}
					loading={metadataSearchFlow.isSearching || apply.isPending}
					title={
						enrichment
							? t("libraryEnrichment.single", "补全数据源")
							: t(
									"pages.Detail.DataSourceUpdate.confirmUpdateTitle",
									"确认更新数据源",
								)
					}
				/>
			)}
		</Box>
	);
};
