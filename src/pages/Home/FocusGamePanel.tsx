import ChevronLeftIcon from "@mui/icons-material/ChevronLeft";
import ChevronRightIcon from "@mui/icons-material/ChevronRight";
import HistoryIcon from "@mui/icons-material/History";
import InfoOutlinedIcon from "@mui/icons-material/InfoOutlined";
import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import StopIcon from "@mui/icons-material/Stop";
import {
	Alert,
	Box,
	Button,
	ButtonBase,
	Chip,
	CircularProgress,
	IconButton,
	Paper,
	Skeleton,
	Typography,
} from "@mui/material";
import { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";
import { getCardsGridColumns } from "@/components/Cards/CardsGridLayout";
import { SmartImage } from "@/components/SmartImage";
import type { GameData, TimeTrackingMode } from "@/types";
import type { GameId } from "@/types/identity";
import { formatPlayTime, formatRelativeTime } from "@/utils/dateTime";
import { getGameDisplayName } from "@/utils/game";
import { getVisibleCover } from "./homeData";
import { RunningGameTimer } from "./RunningGameTimer";

interface FocusRealTimeState {
	currentSessionMinutes: number;
	currentSessionSeconds: number;
	startTime: number;
	timeTrackingMode: TimeTrackingMode;
}

interface FocusGamePanelProps {
	game: GameData | null;
	isRunning: boolean;
	realTimeState?: FocusRealTimeState;
	lastPlayed?: number;
	weekPlayTime: number;
	totalPlayTime?: number;
	recentGames: GameData[];
	lastPlayedMap: ReadonlyMap<string, number>;
	lastPlayedLoaded: boolean;
	lastPlayedError: boolean;
	lastPlayedFetching: boolean;
	onRetryLastPlayed: () => void;
	replaceNsfwCover: boolean;
	isStopping: boolean;
	onLaunch: (game: GameData) => void;
	onStop: () => void;
	onSelectRecent: (gameId: GameId) => void;
}

export function FocusGamePanel({
	game,
	isRunning,
	realTimeState,
	lastPlayed,
	weekPlayTime,
	totalPlayTime,
	recentGames,
	lastPlayedMap,
	lastPlayedLoaded,
	lastPlayedError,
	lastPlayedFetching,
	onRetryLastPlayed,
	replaceNsfwCover,
	isStopping,
	onLaunch,
	onStop,
	onSelectRecent,
}: FocusGamePanelProps) {
	const { t } = useTranslation();
	const hasPlayed = lastPlayed !== undefined;
	const coverUrl = game ? getVisibleCover(game, replaceNsfwCover) : "";

	const recentListRef = useRef<HTMLDivElement>(null);
	const [edges, setEdges] = useState({ start: true, end: true });
	const recentCount = game ? recentGames.length : 0;
	useLayoutEffect(() => {
		const list = recentListRef.current;
		if (!list || !recentCount) return;
		const update = () => {
			const start = list.scrollLeft <= 1;
			const end = list.scrollLeft + list.clientWidth >= list.scrollWidth - 1;
			setEdges((old) =>
				old.start === start && old.end === end ? old : { start, end },
			);
		};
		update();
		const observer = new ResizeObserver(([entry]) => {
			const width = entry.contentRect.width;
			const compactColumns = getCardsGridColumns(width, 132);
			// 前四张紧凑排列，第五张起为游戏名留出更宽的空间。
			const columns =
				compactColumns < 4
					? compactColumns
					: Math.max(4, getCardsGridColumns(width, 176));
			list.style.setProperty("--recent-columns", String(columns));
			update();
		});
		observer.observe(list);
		list.addEventListener("scroll", update);
		return () => {
			observer.disconnect();
			list.removeEventListener("scroll", update);
		};
	}, [recentCount]);

	function pageRecent(direction: number) {
		const list = recentListRef.current;
		const first = list?.children[0];
		const second = list?.children[1];
		if (!list || !first || !second) return;
		const stride =
			second.getBoundingClientRect().left - first.getBoundingClientRect().left;
		if (stride <= 0) return;
		const count = Math.round(list.clientWidth / stride);
		const index = Math.round(list.scrollLeft / stride);
		list.scrollTo({
			left: (index + direction * count) * stride,
			behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches
				? "instant"
				: "smooth",
		});
	}

	return (
		<Paper
			variant="outlined"
			sx={{
				"@container (max-height: 355px)": {
					"& .recent-heading, & .recent-list": { display: "none" },
				},
			}}
			className="relative min-h-0 flex flex-col [container-type:size] overflow-hidden !bg-[var(--mui-palette-grey-900)] !text-white"
		>
			{lastPlayedError ? (
				<Alert
					severity="error"
					className="relative z-2 mx-4 mt-4"
					action={
						<Button
							color="inherit"
							size="small"
							disabled={lastPlayedFetching}
							onClick={onRetryLastPlayed}
						>
							{t("common.retry", "重试")}
						</Button>
					}
				>
					{t("common.lastPlayedLoadFailed", "最近游玩记录读取失败")}
				</Alert>
			) : null}
			{game ? (
				<>
					<SmartImage
						src={coverUrl}
						alt=""
						className="pointer-events-none absolute inset-0 h-full w-full object-cover opacity-25"
					/>
					<Box className="relative flex flex-1 flex-col">
						<Box className="pointer-events-none absolute [--cover-inset:clamp(16px,min(1.6vw,2.8vh),48px)] inset-y-[var(--cover-inset)] right-[var(--cover-inset)] w-[45%] flex items-center justify-end [container-type:size]">
							<SmartImage
								src={coverUrl}
								alt=""
								className="block h-auto max-h-full max-w-full rounded-xl shadow-lg"
								style={{
									width: "min(100cqw, calc(100cqh * var(--cover-ratio, 1)))",
								}}
								onLoad={({ currentTarget: image }) =>
									image.style.setProperty(
										"--cover-ratio",
										String(image.naturalWidth / image.naturalHeight),
									)
								}
							/>
						</Box>
						<Box className="relative flex flex-1 items-center w-[52%]">
							<Box className="min-w-0 flex flex-col py-4 pl-5 min-[1200px]:pl-6">
								<Chip
									label={
										isRunning
											? t("home.focus.running", "正在运行")
											: hasPlayed
												? t("home.focus.continue", "继续游戏")
												: t("home.random.start", "启动游戏")
									}
									size="small"
									className="!self-start !bg-[rgba(37,99,235,.72)] !font-700 !text-white"
								/>
								<Typography
									component="h1"
									className="mt-3 line-clamp-2 text-[26px] leading-[1.2] font-800 min-[1200px]:text-[34px]"
									title={getGameDisplayName(game)}
								>
									{getGameDisplayName(game)}
								</Typography>
								<Box className="mt-2">
									{isRunning && realTimeState ? (
										<RunningGameTimer {...realTimeState} />
									) : !lastPlayedLoaded ? (
										<Skeleton width={180} />
									) : (
										<Typography className="text-[rgba(255,255,255,.78)]">
											{lastPlayed
												? t("home.focus.lastPlayed", "上次游玩：{{time}}", {
														time: formatRelativeTime(lastPlayed),
													})
												: t("home.focus.notPlayed", "还没有游玩记录")}
										</Typography>
									)}
								</Box>
								<Typography className="mt-1 text-[rgba(255,255,255,.78)]">
									{t("home.focus.playTime", "本周 {{week}} · 总计 {{total}}", {
										week: formatPlayTime(weekPlayTime),
										total: formatPlayTime(totalPlayTime ?? 0),
									})}
								</Typography>
								<Box className="mt-3 flex flex-wrap gap-2.5">
									{isRunning ? (
										<Button
											variant="contained"
											color="error"
											startIcon={
												isStopping ? (
													<CircularProgress size={16} color="inherit" />
												) : (
													<StopIcon />
												)
											}
											disabled={isStopping}
											onClick={onStop}
										>
											{isStopping
												? t(
														"components.LaunchModal.stoppingGame",
														"停止游戏中...",
													)
												: t("components.LaunchModal.stopGame", "停止游戏")}
										</Button>
									) : (
										<Button
											variant="contained"
											startIcon={<PlayArrowIcon />}
											onClick={() => onLaunch(game)}
										>
											{t("home.random.start", "启动游戏")}
										</Button>
									)}
									<Button
										component={Link}
										to={`/libraries/${game.id}`}
										variant="outlined"
										startIcon={<InfoOutlinedIcon />}
										className="!border-[rgba(255,255,255,.55)] !text-white hover:!border-white hover:!bg-[rgba(255,255,255,.08)]"
									>
										{t("home.focus.details", "查看详情")}
									</Button>
								</Box>
							</Box>
						</Box>
						{recentGames.length > 0 ? (
							<Box className="recent-heading relative box-border w-[52%] flex items-center gap-2 pb-1.5 pl-5 min-[1200px]:pl-6">
								<HistoryIcon fontSize="small" />
								<Typography variant="body2" fontWeight={700}>
									{t("home.focus.recent", "最近玩过")}
								</Typography>
								<Box className="flex gap-1">
									<IconButton
										size="small"
										color="inherit"
										disabled={edges.start}
										aria-label={t("home.focus.previousPage", "上一页")}
										onClick={() => pageRecent(-1)}
										className="disabled:!text-white/30"
									>
										<ChevronLeftIcon fontSize="small" />
									</IconButton>
									<IconButton
										size="small"
										color="inherit"
										disabled={edges.end}
										aria-label={t("home.focus.nextPage", "下一页")}
										onClick={() => pageRecent(1)}
										className="disabled:!text-white/30"
									>
										<ChevronRightIcon fontSize="small" />
									</IconButton>
								</Box>
							</Box>
						) : null}
					</Box>
					{recentGames.length > 0 ? (
						<Box className="recent-list relative min-w-0 px-5 pb-4 min-[1200px]:px-6">
							<Box
								ref={recentListRef}
								className="flex snap-x snap-mandatory gap-4 overflow-x-auto overscroll-x-contain [scrollbar-width:none]"
							>
								{recentGames.map((recentGame) => {
									const recentLastPlayed = lastPlayedMap.get(recentGame.id);
									return (
										<ButtonBase
											key={recentGame.id}
											onClick={() => onSelectRecent(recentGame.id)}
											className="h-13 snap-start w-[calc((100%+1rem)/var(--recent-columns,1)-1rem)] min-w-0 shrink-0 flex justify-start overflow-hidden rounded-2xl border border-solid bg-[rgba(7,13,27,.48)] text-left"
											sx={{
												borderColor:
													game.id === recentGame.id
														? "primary.light"
														: "rgba(255,255,255,.22)",
											}}
										>
											<SmartImage
												src={getVisibleCover(recentGame, replaceNsfwCover)}
												loading="lazy"
												alt=""
												className="h-full w-[50px] shrink-0 object-cover"
											/>
											<Box className="min-w-0 px-2">
												<Typography variant="body2" fontWeight={700} noWrap>
													{getGameDisplayName(recentGame)}
												</Typography>
												<Typography
													variant="caption"
													className="text-[rgba(255,255,255,.66)]"
													noWrap
												>
													{recentLastPlayed
														? formatRelativeTime(recentLastPlayed)
														: t("home.focus.notPlayedShort", "未游玩")}
												</Typography>
											</Box>
										</ButtonBase>
									);
								})}
							</Box>
						</Box>
					) : null}
				</>
			) : lastPlayedError ? null : (
				<Skeleton variant="rectangular" width="100%" height="100%" />
			)}
		</Paper>
	);
}
