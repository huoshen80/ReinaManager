import type { TFunction } from "i18next";
import type { GameSession, StatisticsDistribution } from "@/types";
import { formatPlayTime } from "@/utils/dateTime";
import { getGameDisplayName, getVisibleGameCover } from "@/utils/game";
import type { Report } from "./report";

const percent = (n: number) => `${Math.round(n * 100)}%`;
const pad = (n: number) => String(n).padStart(2, "0");

export function describe(
	report: Report,
	sessions: StatisticsDistribution | undefined,
	locale: string,
	t: TFunction,
	replaceCover: boolean,
) {
	const {
		ranking,
		totalPlayTime,
		activeDays,
		streak,
		peak,
		months,
		companion,
		classic,
		reunion,
		days,
	} = report;
	const year = report.startDate.slice(0, 4);
	const count = sessions?.session_count ?? 0;
	const top = ranking[0];
	const activeMonths = months.filter((m) => m.playtime > 0).length;
	const best = months.reduce((a, b) => (b.playtime > a.playtime ? b : a));
	const highlights: string[] = [];
	if (activeMonths > 1)
		highlights.push(
			t(
				"pages.AnnualReport.busiest",
				"{{month}}，你在故事里度过了 {{time}}，占全年 {{share}}。",
				{
					month: new Date(`${best.date}-01T00:00:00`).toLocaleString(locale, {
						month: "long",
					}),
					time: formatPlayTime(best.playtime),
					share: percent(best.playtime / totalPlayTime),
				},
			),
		);
	if (report.returning)
		highlights.push(
			t(
				"pages.AnnualReport.returning",
				"其中 {{num}} 部作品，在往年也留下过记录。",
				{ num: report.returning },
			),
		);
	if (companion.days > 1)
		highlights.push(
			t(
				"pages.AnnualReport.companion",
				"在 {{days}} 个不同的日子里，你都打开过《{{name}}》。",
				{ days: companion.days, name: getGameDisplayName(companion.game) },
			),
		);
	if (classic)
		highlights.push(
			t(
				"pages.AnnualReport.era",
				"跨越 {{years}} 年，你遇见了 {{date}} 年发行的《{{name}}》。",
				{
					years: Number(year) - classic.year,
					date: String(classic.year),
					name: getGameDisplayName(classic.game),
				},
			),
		);
	const facts = [
		{
			label: t("pages.AnnualReport.games", "游玩作品"),
			value: report.playedGames,
		},
		{ label: t("pages.AnnualReport.days", "活跃天数"), value: activeDays },
		{
			label: t("pages.AnnualReport.average", "活跃日均时长"),
			value: formatPlayTime(report.averageActiveDayPlayTime),
		},
	];
	if (count)
		facts.push({
			label: t("pages.AnnualReport.sessions", "游玩次数"),
			value: count,
		});
	const records: { label: string; value: string; detail: string }[] = [];
	const gameRecords: typeof records = [];
	const first = sessions?.first;
	const longest = sessions?.longest;
	const latest = sessions?.latest_end;
	const firstLabel = t("pages.AnnualReport.first", "年内首次启动");
	function sessionRecord(
		session: GameSession,
		label: string,
		at: number,
		duration?: string,
	) {
		const date = new Date(at * 1000);
		const clock = date.toLocaleTimeString(locale, {
			hour: "2-digit",
			minute: "2-digit",
			hourCycle: "h23",
		});
		const game = ranking.find((item) => item.game.id === session.game_id)?.game;
		return {
			label,
			value: duration ?? clock,
			detail: [
				date.toLocaleDateString(locale, {
					month: "long",
					day: "numeric",
					...(date.getFullYear() !== Number(year) && { year: "numeric" }),
				}),
				duration && clock,
				game && getGameDisplayName(game),
			]
				.filter(Boolean)
				.join(" · "),
		};
	}
	if (first && first.session_id !== longest?.session_id)
		records.push(sessionRecord(first, firstLabel, first.start_time));
	records.push({
		label: t("pages.AnnualReport.peak", "最投入的一天"),
		value: formatPlayTime(peak.playtime),
		detail: peak.date,
	});
	if (streak > 1) {
		const from = new Date(
			Date.parse(report.streakEnd) - (streak - 1) * 86400000,
		)
			.toISOString()
			.slice(0, 10);
		records.push({
			label: t("pages.AnnualReport.streak", "最长连续游玩天数"),
			value: t("pages.AnnualReport.dayCount", "{{num}} 天", { num: streak }),
			detail: `${from} — ${report.streakEnd}`,
		});
	}
	if (reunion)
		gameRecords.push({
			label: t("pages.AnnualReport.reunion", "相隔 {{gap}} 天，再次相遇", {
				gap: reunion.gap,
			}),
			value: reunion.date,
			detail: getGameDisplayName(reunion.game),
		});
	if (latest?.end_time)
		records.push(
			sessionRecord(
				latest,
				t("pages.AnnualReport.latestEnd", "最晚的一次游玩 · 结束时间"),
				latest.end_time,
			),
		);
	if (longest)
		gameRecords.unshift(
			sessionRecord(
				longest,
				[
					first?.session_id === longest.session_id && firstLabel,
					t("pages.AnnualReport.longest", "最长单次游玩"),
				]
					.filter(Boolean)
					.join(" · "),
				longest.start_time,
				formatPlayTime(longest.duration ?? 0),
			),
		);
	const calendar = [];
	for (
		let ms = Date.parse(report.startDate);
		ms <= Date.parse(report.endDate);
		ms += 86400000
	) {
		const date = new Date(ms).toISOString().slice(0, 10);
		const minutes = days.get(date) ?? 0;
		if (date.endsWith("-01"))
			calendar.push({
				month: date.slice(5, 7),
				opacity: 1,
				label: date.slice(0, 7),
			});
		calendar.push({
			label: `${date} · ${formatPlayTime(minutes)}`,
			opacity: minutes
				? 0.25 + 0.75 * Math.sqrt(minutes / peak.playtime)
				: 0.055,
		});
	}
	const brands = report.brands.map(({ name, value }) => ({
		name,
		time: formatPlayTime(value),
		width: percent(value / report.brands[0].value),
	}));

	return {
		year,
		start: report.startDate,
		end: report.endDate,
		summaryTitle: t("pages.AnnualReport.summaryTitle", "年度游玩概览"),
		timeLabel: t("home.stats.totalPlayTime", "总游戏时长"),
		time: formatPlayTime(totalPlayTime),
		highlightsTitle: t("pages.AnnualReport.highlightsTitle", "这一年的小发现"),
		intro: t("pages.AnnualReport.intro", "这一年，与你相伴的故事"),
		facts,
		records,
		highlights: highlights.map((text) => ({ text })),
		calendar,
		brands,
		gameRecords,
		rank: t("pages.AnnualReport.rank", "陪伴最久的作品"),
		monthsLabel: t("pages.AnnualReport.months", "每月的主角"),
		monthlyHint: t("pages.AnnualReport.monthTotal", "每月总时长与当月代表作"),
		moments: t("pages.AnnualReport.moments", "值得记住的日子"),
		calendarLabel: t("pages.AnnualReport.calendar", "这一年的足迹"),
		calendarHint: t(
			"pages.AnnualReport.hint",
			"每行一个月，每格一天。颜色越明显，游玩时间越长。",
		),
		spotlight: gameRecords.length
			? brands.length
				? t("pages.AnnualReport.spotlight", "难忘的作品与品牌")
				: t("pages.AnnualReport.memories", "回忆碎片")
			: brands.length
				? t("pages.AnnualReport.brands", "投入时间最多的品牌")
				: "",
		brandLabel:
			brands.length && gameRecords.length
				? t("pages.AnnualReport.brands", "投入时间最多的品牌")
				: "",
		games: ranking.slice(0, 5).map(({ game, playtime }, i) => ({
			position: pad(i + 1),
			name: getGameDisplayName(game),
			cover: getVisibleGameCover(game, replaceCover),
			duration: formatPlayTime(playtime),
			share: percent(playtime / totalPlayTime),
			width: percent(playtime / top.playtime),
		})),
		months: months.map(({ date, winner, playtime }) => ({
			month: date.slice(5),
			name: winner ? getGameDisplayName(winner.game) : "",
			cover: winner ? getVisibleGameCover(winner.game, replaceCover) : "",
			duration: playtime ? formatPlayTime(playtime) : "—",
			width: percent(playtime / best.playtime),
		})),
	};
}
