import Close from "@mui/icons-material/Close";
import { CircularProgress, Dialog, MenuItem, Select } from "@mui/material";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStatisticsDistribution } from "@/hooks/queries/useStats";
import type { GameData, GameStatistics } from "@/types";
import { formatLocalDate } from "../Stats/statsData";
import { describe } from "./describe";
import { buildReport, reportYears } from "./report";
import { Story } from "./Story";
import {
	appIcon,
	character,
	type Design,
	exportAlbum,
	type ReportScope,
	renderAlbum,
} from "./template";
import "./report.css";

interface Props {
	games: readonly GameData[];
	statistics: ReadonlyMap<number, GameStatistics>;
	replaceCover: boolean;
	onClose: () => void;
}
export default function AnnualReport({
	games,
	statistics,
	replaceCover,
	onClose,
}: Props) {
	const { t, i18n } = useTranslation();
	const today = formatLocalDate(new Date());
	const years = useMemo(
		() => reportYears(games, statistics, today),
		[games, statistics, today],
	);
	const [selected, select] = useState("");
	const year = years.includes(selected) ? selected : years[0];
	const [design, setDesign] = useState<Design>("reina");
	const [scope, setScope] = useState<ReportScope | null>(null);
	const menuProps = {
		slotProps: {
			paper: { className: scope ? "rr-menu" : `rr-menu rr-menu-${design}` },
		},
	};
	const [hideCovers, setHideCovers] = useState(false);
	const [signature, setSignature] = useState("");
	const [note, setNote] = useState("");
	const [busy, setBusy] = useState(false);
	const [message, setMessage] = useState("");
	const [success, setSuccess] = useState("");
	const [article, setArticle] = useState<HTMLElement | null>(null);
	const host = useRef<HTMLDivElement>(null);
	const report = useMemo(
		() => (year ? buildReport(games, statistics, year, today) : null),
		[games, statistics, year, today],
	);
	const ids = useMemo(() => games.map((g) => g.id), [games]);
	const query = useStatisticsDistribution(
		ids,
		report?.startDate ?? "",
		report?.endDate ?? "",
		{ enabled: !!report },
	);
	const data = useMemo(
		() =>
			report && !query.isLoading
				? describe(report, query.data, i18n.language, t, replaceCover)
				: null,
		[report, query.isLoading, query.data, i18n.language, t, replaceCover],
	);
	useLayoutEffect(() => {
		const target = host.current;
		setArticle(null);
		setMessage("");
		setSuccess("");
		if (!scope || !target || !data) return;
		const shadow = target.shadowRoot ?? target.attachShadow({ mode: "open" });
		shadow.replaceChildren();
		let cancelled = false;
		const observer = new ResizeObserver(() => {
			const node = shadow.querySelector("article");
			if (node) node.style.zoom = String(Math.min(1, target.clientWidth / 720));
		});
		renderAlbum(design, data, i18n.language, scope, hideCovers)
			.then(({ article, missing }) => {
				if (cancelled) return;
				shadow.replaceChildren(article);
				if (target.parentElement) observer.observe(target.parentElement);
				setArticle(article);
				if (missing)
					setMessage(
						t("pages.AnnualReport.missing", "部分封面无法加载，已使用占位图。"),
					);
			})
			.catch(() => {
				if (!cancelled)
					setMessage(t("pages.AnnualReport.error", "导出失败，请重试"));
			});
		return () => {
			cancelled = true;
			observer.disconnect();
			shadow.replaceChildren();
		};
	}, [design, data, i18n.language, t, scope, hideCovers]);
	useLayoutEffect(() => {
		if (!article) return;
		for (const [key, text] of Object.entries({ note, signature })) {
			const el = article.querySelector<HTMLElement>(`[data-text="${key}"]`);
			if (el) {
				el.textContent = text.trim();
				el.hidden = !el.textContent;
			}
		}
	}, [article, note, signature]);
	async function save(format: "html" | "png" | "copy") {
		if (!article) return;
		setBusy(true);
		setSuccess("");
		setMessage("");
		try {
			if (await exportAlbum(article, format, year)) {
				setSuccess(
					format === "copy"
						? t("pages.AnnualReport.copied", "已复制")
						: t("pages.AnnualReport.saved", "已保存"),
				);
			}
		} catch {
			setMessage(t("pages.AnnualReport.error", "导出失败，请重试"));
		} finally {
			setBusy(false);
		}
	}
	return (
		<Dialog
			open
			fullScreen
			onClose={onClose}
			aria-label={t("pages.AnnualReport.title", "年度回顾")}
			slotProps={{
				paper: { className: scope ? "rr" : `rr rr-immersive rr-${design}` },
			}}
		>
			<header className="flex items-center gap-4">
				<strong>
					<img src={appIcon} alt="" width="34" height="34" />
					ReinaManager
				</strong>
				{year && (
					<>
						<Select
							className="rr-picker"
							inputProps={{
								"aria-label": t("pages.AnnualReport.year", "选择年份"),
							}}
							MenuProps={menuProps}
							value={year}
							disabled={busy}
							onChange={(e) => select(e.target.value)}
						>
							{years.map((y) => (
								<MenuItem key={y} value={y}>
									{y}
								</MenuItem>
							))}
						</Select>
						<Select
							className="rr-picker"
							inputProps={{
								"aria-label": t("pages.AnnualReport.style", "报告模板"),
							}}
							MenuProps={menuProps}
							value={design}
							disabled={busy}
							onChange={(e) =>
								setDesign(e.target.value === "sora" ? "sora" : "reina")
							}
						>
							<MenuItem value="reina">
								{character.reina} ·{" "}
								{t("pages.AnnualReport.goldenTheme", "金色时光")}
							</MenuItem>
							<MenuItem value="sora">
								{character.sora} ·{" "}
								{t("pages.AnnualReport.soraTheme", "月下星笺")}
							</MenuItem>
						</Select>
					</>
				)}

				<button
					className="ml-auto"
					type="button"
					aria-label={t("common.close", "关闭")}
					onClick={onClose}
				>
					<Close />
				</button>
			</header>
			{!report ? (
				<h2 className="m-auto">
					{t("pages.AnnualReport.empty", "还没有可回顾的游玩记录")}
				</h2>
			) : data ? (
				<Story
					key={design + year}
					data={data}
					design={design}
					sharing={!!scope}
					onShare={setScope}
				>
					<div className="rr-studio">
						<aside>
							<button
								type="button"
								disabled={busy}
								onClick={() => setScope(null)}
							>
								← {t("components.AppLayout.back", "返回")}
							</button>
							<h2>
								{scope === "overview"
									? t("pages.AnnualReport.overview", "导出概览")
									: t("pages.AnnualReport.full", "导出完整年度报告")}
							</h2>
							<fieldset disabled={busy} onChange={() => setSuccess("")}>
								<label>
									{t("pages.AnnualReport.nickname", "署名（选填）")}
									<input
										maxLength={32}
										value={signature}
										onChange={(e) => setSignature(e.target.value)}
									/>
								</label>
								<label>
									{t("pages.AnnualReport.note", "写给自己的话（选填）")}
									<textarea
										maxLength={160}
										rows={3}
										value={note}
										onChange={(e) => setNote(e.target.value)}
									/>
								</label>
								<label className="flex gap-2 items-center">
									<input
										type="checkbox"
										checked={hideCovers}
										onChange={(e) => setHideCovers(e.target.checked)}
									/>
									{t("pages.AnnualReport.hideCovers", "隐藏游戏封面")}
								</label>
								<button
									type="button"
									className="rr-primary"
									disabled={!article}
									onClick={() => save("png")}
								>
									{t("pages.AnnualReport.long", "保存长图")}
								</button>
								<div className="flex gap-2">
									<button
										type="button"
										disabled={!article}
										onClick={() => save("html")}
									>
										{t("pages.AnnualReport.offline", "导出 HTML")}
									</button>
									<button
										type="button"
										disabled={!article}
										onClick={() => save("copy")}
									>
										{t("pages.AnnualReport.copy", "复制图片")}
									</button>
								</div>
							</fieldset>

							<div className="rr-status" role="status">
								{busy ? (
									t("pages.AnnualReport.processing", "正在处理…")
								) : success ? (
									<span>
										<b aria-hidden="true">✓</b> {success}
									</span>
								) : (
									message
								)}
							</div>
						</aside>
						<div className="rr-preview">
							{!article && !message && <CircularProgress color="inherit" />}
							<div className="rr-host" ref={host} />
						</div>
					</div>
				</Story>
			) : (
				<CircularProgress className="m-auto" color="inherit" />
			)}
			{query.isError && (
				<div role="alert">
					{t("pages.AnnualReport.loadError", "会话统计加载失败")}{" "}
					<button type="button" onClick={() => query.refetch()}>
						{t("common.retry", "重试")}
					</button>
				</div>
			)}
		</Dialog>
	);
}
