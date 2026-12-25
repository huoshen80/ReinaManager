import { useMemo } from "react";
import { useSessionSummary } from "@/hooks/queries/useStats";
import { fileService } from "@/services/invoke";
import type { GameData, GameStatistics } from "@/types";
import type { GameId } from "@/types/identity";
import { formatPlayTime } from "@/utils/dateTime";
import { getGameDisplayName, getVisibleGameCover } from "@/utils/game";
import { getDeveloperNames } from "@/utils/game/gameIndex";
import appIcon from "../../../src-tauri/icons/128x128.png";
import {
	buildStatisticsOverview,
	formatLocalDate,
	parseLocalDate,
} from "../Stats/statsData";

export type { GameSession, SessionSummary } from "@/types";
export const resources = {
	appIcon,
	fallbackCover: "/images/default.png",
	formatPlayTime,
};

export interface ReportSource {
	games: readonly GameData[];
	statistics: ReadonlyMap<GameId, GameStatistics>;
	replaceCover: boolean;
}

export function saveReport(blob: Blob, year: string, overview: boolean) {
	return fileService.saveExportFile(
		blob,
		`ReinaManager-${year}${overview ? "-overview" : ""}`,
	);
}

// 仅从可见作品生成年度数据，保留往年记录用于计算重逢间隔。
export function useReportSource(
	{ games, statistics, replaceCover }: ReportSource,
	selected: string,
) {
	const today = formatLocalDate(new Date());
	const { years, stats, ids } = useMemo(() => {
		const years = new Set<string>();
		const stats = new Map<GameId, GameStatistics>();
		for (const { id } of games) {
			const entry = statistics.get(id);
			if (!entry?.daily_stats) continue;
			const daily_stats = entry.daily_stats.filter(
				({ date, playtime }) =>
					date <= today &&
					playtime > 0 &&
					Number.isFinite(playtime) &&
					parseLocalDate(date),
			);
			for (const { date } of daily_stats) years.add(date.slice(0, 4));
			if (daily_stats.length) stats.set(id, { ...entry, daily_stats });
		}
		return {
			years: [...years].sort().reverse(),
			stats,
			ids: games.map((g) => g.id),
		};
	}, [games, statistics, today]);
	const year = years.includes(selected) ? selected : years[0];
	const startDate = year ? `${year}-01-01` : "";
	const endDate = !year ? "" : today.startsWith(year) ? today : `${year}-12-31`;
	const {
		data: sessions,
		isLoading,
		isError,
		refetch,
	} = useSessionSummary(ids, startDate, endDate);
	const overview = useMemo(() => {
		if (!year) return null;
		const result = buildStatisticsOverview(games, stats, {
			startDate,
			endDate,
			groupByMonth: true,
		});
		return {
			totalPlayTime: result.totalPlayTime,
			averageActiveDayPlayTime: result.averageActiveDayPlayTime,
			activeDays: result.activeDays,
			playedGames: result.playedGames,
			trend: result.trend,
			year,
			startDate,
			endDate,
			ranking: result.ranking.map(({ game, playtime }) => ({
				playtime,
				game: {
					id: game.id,
					date: game.date,
					name: getGameDisplayName(game),
					cover: getVisibleGameCover(game, replaceCover),
					brands: getDeveloperNames(game.developer, ""),
					daily: stats.get(game.id)?.daily_stats ?? [],
				},
			})),
		};
	}, [games, stats, year, startDate, endDate, replaceCover]);
	return {
		years,
		year,
		overview,
		sessions,
		isLoading,
		retry: isError ? refetch : undefined,
	};
}
export type ReportOverview = NonNullable<
	ReturnType<typeof useReportSource>["overview"]
>;
