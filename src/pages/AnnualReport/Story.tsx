import {
	type ReactNode,
	useEffect,
	useLayoutEffect,
	useMemo,
	useRef,
	useState,
} from "react";
import { useTranslation } from "react-i18next";
import base from "./album.css?raw";
import type { describe } from "./describe";
import css from "./story.css?raw";
import {
	art,
	character,
	createAlbum,
	type Design,
	type ReportScope,
} from "./template";

type Props = {
	data: ReturnType<typeof describe>;
	design: Design;
	sharing: boolean;
	onShare: (scope: ReportScope) => void;
	children: ReactNode;
};
export function Story({ data, design, sharing, onShare, children }: Props) {
	const { t } = useTranslation();
	const [page, setPage] = useState(sharing ? Infinity : 0);
	const host = useRef<HTMLDivElement>(null);
	const wheel = useRef(0);
	const chapters = useMemo(
		() => Array.from(createAlbum(data).children) as HTMLElement[],
		[data],
	);
	const last = chapters.length - 1;
	const index = Math.min(page, last);
	const current = chapters[index];
	const first = index === 0;
	const final = index === last;
	const guide = current.dataset.pose && art[design][current.dataset.pose];
	const labels = chapters.map((el, i) =>
		i === 0
			? data.intro
			: i === chapters.length - 1
				? t("pages.AnnualReport.share", "导出年度回顾")
				: el.querySelector("h2")?.textContent ||
					t("pages.AnnualReport.memories", "回忆碎片"),
	);
	useLayoutEffect(() => {
		const target = host.current;
		if (!target) return;
		const shadow = target.shadowRoot ?? target.attachShadow({ mode: "open" });
		const style = document.createElement("style");
		style.textContent = base + css;
		const node = current.cloneNode(true) as HTMLElement;
		node.querySelectorAll<HTMLElement>(".month").forEach((card, i) => {
			const { detail, name, duration } = data.months[i];
			if (!detail) return;
			card.tabIndex = 0;
			card.dataset.detail = detail;
			card.setAttribute("aria-label", `${name} · ${duration} · ${detail}`);
		});
		for (const img of node.querySelectorAll<HTMLImageElement>(
			"img[data-source]",
		)) {
			img.src = img.dataset.source ?? "";
			img.onerror = () => {
				img.onerror = null;
				img.src = data.fallbackCover;
			};
		}
		node
			.querySelectorAll(
				".brands div,.game,.month,.records div,.facts div,.calendar i,aside p",
			)
			.forEach((item, i) => {
				if (item instanceof HTMLElement)
					item.style.setProperty("--i", String(i));
			});
		shadow.replaceChildren(style, node);
	}, [current, data]);
	useEffect(() => {
		if (sharing) return;
		function handle(e: KeyboardEvent) {
			if (
				(e.target instanceof Element &&
					e.target.closest('[role="combobox"], [role="listbox"]')) ||
				e.target instanceof HTMLInputElement ||
				e.target instanceof HTMLTextAreaElement ||
				e.altKey ||
				e.ctrlKey ||
				e.metaKey
			)
				return;
			if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
				e.preventDefault();
				setPage(
					Math.max(
						0,
						Math.min(last, index + (e.key === "ArrowRight" ? 1 : -1)),
					),
				);
			}
		}
		window.addEventListener("keydown", handle);
		return () => window.removeEventListener("keydown", handle);
	}, [last, index, sharing]);
	if (sharing) return children;
	return (
		<>
			<div
				className="rr-reader"
				key={index}
				onWheel={(e) => {
					const el = e.currentTarget;
					if (
						e.ctrlKey ||
						Math.abs(e.deltaY) < 18 ||
						Date.now() - wheel.current < 650
					)
						return;
					if (
						e.deltaY > 0
							? el.scrollTop + el.clientHeight < el.scrollHeight - 1
							: el.scrollTop > 1
					)
						return;
					wheel.current = Date.now();
					setPage(Math.min(last, Math.max(0, index + Math.sign(e.deltaY))));
				}}
			>
				<div
					className="rr-scene"
					data-pose={current.dataset.pose}
					data-wide={!guide}
					data-edge={first || final}
				>
					<div className="rr-script" aria-live="polite">
						<div className="rr-kicker">
							✦　
							{first
								? t("pages.AnnualReport.title", "年度回顾")
								: `CHAPTER　${String(index).padStart(2, "0")}`}
						</div>
						{final ? (
							<>
								<h1>{t("pages.AnnualReport.share", "导出年度回顾")}</h1>
								<p className="rr-line">
									{t(
										"pages.AnnualReport.scopeHint",
										"概览收录年度统计和游玩时长前三的作品，完整报告保留全部章节。",
									)}
								</p>
								<div className="flex gap-3 flex-wrap">
									<button
										className="rr-turn"
										type="button"
										onClick={() => onShare("overview")}
									>
										{t("pages.AnnualReport.overview", "导出概览")}
									</button>
									<button type="button" onClick={() => onShare("full")}>
										{t("pages.AnnualReport.full", "导出完整年度报告")}
									</button>
								</div>
							</>
						) : (
							<div
								className={design === "reina" ? "gold" : undefined}
								ref={host}
							/>
						)}
						{first && (
							<>
								{" "}
								<p className="rr-line">
									{design === "reina"
										? t(
												"pages.AnnualReport.greeting",
												"我把这一年的故事都收好了。一起翻开看看吧。",
											)
										: t(
												"pages.AnnualReport.starGreeting",
												"每一次相遇，都是今晚的一颗星。",
											)}
								</p>
								<button
									type="button"
									className="rr-turn"
									onClick={() => setPage(1)}
								>
									{t("pages.AnnualReport.open", "翻开回忆册")}　→
								</button>
							</>
						)}
					</div>
					{guide && (
						<div className="rr-art">
							<img alt={character[design]} src={guide} />
						</div>
					)}
				</div>
			</div>
			<nav className="rr-steps">
				<button
					type="button"
					disabled={first}
					aria-label={t("pages.AnnualReport.previous", "上一页")}
					onClick={() => setPage(index - 1)}
				>
					←
				</button>
				<div>
					{chapters.map((chapter, i) => (
						<button
							key={chapter.querySelector("h2")?.dataset.text ?? chapter.tagName}
							type="button"
							aria-current={i === index ? "step" : undefined}
							aria-label={labels[i]}
							title={labels[i]}
							onClick={() => setPage(i)}
						/>
					))}
				</div>
				<span>
					{String(index + 1).padStart(2, "0")} /{" "}
					{String(chapters.length).padStart(2, "0")}
				</span>
				<button
					type="button"
					aria-label={
						final
							? t("pages.AnnualReport.replay", "再看一次")
							: t("pages.AnnualReport.nextPage", "下一页")
					}
					onClick={() => setPage(final ? 0 : index + 1)}
				>
					{final ? "↺" : "→"}
				</button>
			</nav>
		</>
	);
}
