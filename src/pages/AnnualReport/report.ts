import type { GameData, GameStatistics } from "@/types";
import { getDeveloperNames } from "@/utils/game/gameIndex";
import {
	buildStatisticsOverview,
	parseLocalDate,
	type StatisticsRankingItem,
} from "../Stats/statsData";

const dayNumber = (date: string) => Date.parse(date) / 86400000;

// 同一作品的别名只计一次，跨作品沿用首次出现的展示名。
function addBrandTime(
	totals: Map<string, { name: string; value: number }>,
	labels: string[],
	value: number,
) {
	const seen = new Set<string>();
	for (const label of labels) {
		const name = label.trim().replace(/\s+/gu, " ");
		const key = name.normalize("NFKC").toLowerCase();
		if (!key || seen.has(key)) continue;
		seen.add(key);
		const item = totals.get(key);
		if (item) item.value += value;
		else totals.set(key, { name, value });
	}
}

export function reportYears(
	games: readonly GameData[],
	stats: ReadonlyMap<number, GameStatistics>,
	today: string,
) {
	const years = new Set<string>();
	for (const game of games) {
		for (const { date, playtime } of stats.get(game.id)?.daily_stats ?? []) {
			if (
				date <= today &&
				playtime > 0 &&
				Number.isFinite(playtime) &&
				parseLocalDate(date)
			)
				years.add(date.slice(0, 4));
		}
	}
	return [...years].sort().reverse();
}

export function buildReport(
	games: readonly GameData[],
	stats: ReadonlyMap<number, GameStatistics>,
	year: string,
	today: string,
) {
	const startDate = `${year}-01-01`;
	const endDate = today.startsWith(year) ? today : `${year}-12-31`;
	const overview = buildStatisticsOverview(games, stats, {
		startDate,
		endDate,
		groupByMonth: true,
	});
	const months = overview.trend.map(({ date, playtime }) => ({
		date,
		playtime,
		winner: null as StatisticsRankingItem | null,
	}));
	const days = new Map<string, number>();
	let returning = 0;
	let companion = { game: overview.ranking[0].game, days: 0 };
	const brands = new Map<string, { name: string; value: number }>();
	let classic: { game: GameData; year: number } | undefined;
	let reunion: { game: GameData; date: string; gap: number } | null = null;
	for (const { game, playtime: total } of overview.ranking) {
		const release = Number(game.date?.match(/^\d{4}/)?.[0]);
		if (
			release >= 1900 &&
			release <= Number(year) - 10 &&
			(!classic || release < classic.year)
		)
			classic = { game, year: release };
		addBrandTime(brands, getDeveloperNames(game.developer, ""), total);

		const monthly = Array<number>(12).fill(0);
		const dates: string[] = [];
		for (const { date, playtime } of stats.get(game.id)?.daily_stats ?? []) {
			if (
				date > endDate ||
				playtime <= 0 ||
				!Number.isFinite(playtime) ||
				!parseLocalDate(date)
			)
				continue;
			dates.push(date);
			if (date < startDate) continue;
			days.set(date, (days.get(date) ?? 0) + playtime);
			monthly[Number(date.slice(5, 7)) - 1] += playtime;
		}
		months.forEach((month, i) => {
			if (monthly[i] > (month.winner?.playtime ?? 0))
				month.winner = { game, playtime: monthly[i] };
		});
		dates.sort();
		const playedDays = new Set(dates.filter((date) => date >= startDate)).size;
		if (playedDays > companion.days) companion = { game, days: playedDays };
		if (dates[0] < startDate) returning++;
		for (let i = 1; i < dates.length; i++) {
			if (dates[i] < startDate) continue;
			const gap = dayNumber(dates[i]) - dayNumber(dates[i - 1]);
			if (gap >= 30 && gap > (reunion?.gap ?? 0))
				reunion = { game, date: dates[i], gap };
		}
	}
	let streak = 0,
		run = 0,
		previous = -Infinity;
	let peak = { date: "", playtime: 0 };
	let streakEnd = "";

	for (const [date, playtime] of [...days].sort(([a], [b]) =>
		a.localeCompare(b),
	)) {
		const day = dayNumber(date);

		run = day === previous + 1 ? run + 1 : 1;
		previous = day;
		if (run > streak) {
			streak = run;
			streakEnd = date;
		}
		if (playtime > peak.playtime) peak = { date, playtime };
	}
	return {
		...overview,
		startDate,
		endDate,
		months,
		streak,
		peak,
		reunion,
		days,
		streakEnd,
		companion,
		returning,
		classic,
		brands: [...brands.values()].sort((a, b) => b.value - a.value).slice(0, 3),
	};
}
export type Report = ReturnType<typeof buildReport>;
