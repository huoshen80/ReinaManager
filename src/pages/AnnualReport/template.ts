import { fileService } from "@/services/invoke";
import appIcon from "../../../src-tauri/icons/128x128.png";

export { appIcon };
export type ReportScope = "overview" | "full";

import base from "./album.css?raw";
import layout from "./album.html?raw";
import type { describe } from "./describe";
import golden from "./golden.webp";
import lake from "./lake.webp";
import reina from "./reina.css?raw";
import reinaArt from "./reina.webp";
import reinaEnd from "./reinaEnd.webp";
import reinaMemory from "./reinaMemory.webp";
import reinaRank from "./reinaRank.webp";
import reinaTime from "./reinaTime.webp";
import sora from "./sora.css?raw";
import soraArt from "./sora.webp";
import soraEnd from "./soraEnd.webp";
import soraMemory from "./soraMemory.webp";
import soraRank from "./soraRank.webp";
import soraTime from "./soraTime.webp";

const styles = { reina, sora };
export type Design = keyof typeof styles;
export const character = { reina: "Reina", sora: "Sora" };
export const art: Record<Design, Record<string, string>> = {
	reina: {
		intro: reinaArt,
		time: reinaTime,
		rank: reinaRank,
		memory: reinaMemory,
		end: reinaEnd,
	},
	sora: {
		intro: soraArt,
		time: soraTime,
		rank: soraRank,
		memory: soraMemory,
		end: soraEnd,
	},
};
type Fields = Record<string, unknown>;

// 仅解析内置模板。所有游戏数据和用户输入均作为纯文本写入。
function fill(root: Element, data: Fields) {
	for (const el of Array.from(root.children) as HTMLElement[]) {
		const {
			if: condition,
			list,
			text,
			cover,
			width,
			opacity,
			tooltip,
		} = el.dataset;
		if (
			condition &&
			(!data[condition] ||
				(Array.isArray(data[condition]) && !data[condition].length))
		) {
			el.remove();
			continue;
		}
		if (list) {
			const prototype = el.cloneNode(true) as HTMLElement;
			el.replaceChildren();
			for (const item of data[list] as Fields[]) {
				const copy = prototype.cloneNode(true) as HTMLElement;
				fill(copy, item);
				el.append(...Array.from(copy.childNodes));
			}
			continue;
		}
		if (text) el.textContent = String(data[text] ?? "");
		if (cover) {
			if (!data[cover]) el.remove();
			else el.dataset.source = String(data[cover]);
		}
		if (width) el.style.width = String(data[width]);
		if (opacity) el.style.opacity = String(data[opacity]);
		if (tooltip) el.title = String(data[tooltip]);
		fill(el, data);
	}
}

async function thumbnail(src: string) {
	const image = new Image();
	image.crossOrigin = "anonymous";
	image.src = src;
	await image.decode();
	const canvas = document.createElement("canvas");
	canvas.width = 300;
	canvas.height = 400;
	const ctx = canvas.getContext("2d");
	if (!ctx) throw new Error();
	const scale = Math.max(300 / image.naturalWidth, 400 / image.naturalHeight);
	const w = image.naturalWidth * scale,
		h = image.naturalHeight * scale;
	ctx.drawImage(image, (300 - w) / 2, (400 - h) / 2, w, h);
	return canvas.toDataURL("image/jpeg", 0.85);
}

export function createAlbum(data: ReturnType<typeof describe>) {
	const article = document.createElement("article");
	article.className = "album";
	article.innerHTML = layout;
	fill(article, data);
	return article;
}

async function embed(src: string) {
	const response = await fetch(src);
	if (!response.ok) throw new Error();
	const blob = await response.blob();
	return new Promise<string>((resolve, reject) => {
		const reader = new FileReader();
		reader.onload = () => resolve(String(reader.result));
		reader.onerror = () => reject(reader.error);
		reader.readAsDataURL(blob);
	});
}

export async function renderAlbum(
	design: Design,
	data: ReturnType<typeof describe>,
	lang: string,
	scope: ReportScope,
	hideCovers: boolean,
) {
	const article = createAlbum(data);
	article.lang = lang;
	const style = document.createElement("style");
	style.textContent = base + styles[design];
	article.prepend(style);
	for (const img of article.querySelectorAll<HTMLImageElement>(
		".guide, .farewell",
	))
		img.alt = character[design];
	if (hideCovers)
		for (const img of article.querySelectorAll("img[data-cover]")) img.remove();
	if (scope === "overview") {
		article.classList.add("overview");
		for (const el of article.querySelectorAll(
			"section:not(.summary):not(:has(.ranking)), .game:nth-child(n+4), .chapter-art, .farewell",
		))
			el.remove();
	}
	const header = article.querySelector("header");
	if (header)
		header.style.backgroundImage =
			design === "reina"
				? `linear-gradient(90deg,#fff2cebb,transparent),url(${await embed(golden)})`
				: `linear-gradient(#10132f33,#10132f77),url(${await embed(lake)})`;
	const cache = new Map<string, Promise<string>>();
	let missing = false;
	await Promise.all(
		Array.from(article.querySelectorAll("img"), async (image) => {
			if (!image.dataset.source) {
				image.src = await embed(
					image.dataset.art === "logo"
						? appIcon
						: art[design][image.dataset.art ?? "intro"],
				);
				return;
			}
			const src = image.dataset.source;
			delete image.dataset.source;
			if (!cache.has(src))
				cache.set(
					src,
					thumbnail(src).catch(() => {
						missing = true;
						return thumbnail("/images/default.png").catch(() => "");
					}),
				);
			const url = await cache.get(src);
			if (url) image.src = url;
			else image.remove();
		}),
	);
	return { article, missing };
}

export async function exportAlbum(
	article: HTMLElement,
	format: "html" | "png" | "copy",
	year: string,
) {
	let blob: Blob;
	const clone = article.cloneNode(true) as HTMLElement;
	clone.style.zoom = "";
	if (format === "html") {
		blob = new Blob(
			[
				'<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=720"><title>ReinaManager ' +
					year +
					"</title><style>body{margin:0;background:#17172a}article{margin:auto}</style>",
				clone.outerHTML,
			],
			{ type: "text/html;charset=utf-8" },
		);
	} else {
		const width = article.offsetWidth,
			height = article.offsetHeight;
		if (!width || !height) throw new Error();
		// 使用与预览相同的布局尺寸，所有图片已内嵌，导出不再访问本地协议。
		const xml = new XMLSerializer().serializeToString(clone);
		const svg =
			'<svg xmlns="http://www.w3.org/2000/svg" width="' +
			width * 1.5 +
			'" height="' +
			height * 1.5 +
			'" viewBox="0 0 ' +
			width +
			" " +
			height +
			'"><foreignObject width="100%" height="100%">' +
			xml +
			"</foreignObject></svg>";
		const image = new Image();
		image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
		await image.decode();
		const canvas = document.createElement("canvas");
		canvas.width = image.naturalWidth;
		canvas.height = image.naturalHeight;
		const ctx = canvas.getContext("2d");
		if (!ctx) throw new Error();
		ctx.drawImage(image, 0, 0);
		const png = await new Promise<Blob | null>((resolve) =>
			canvas.toBlob(resolve),
		);
		if (!png) throw new Error();
		blob = png;
	}
	if (format === "copy") {
		await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
		return true;
	}
	return fileService.saveAnnualReport(
		blob,
		year,
		article.classList.contains("overview"),
	);
}
