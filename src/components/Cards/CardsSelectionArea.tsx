import { type ReactNode, useEffect, useLayoutEffect, useRef } from "react";
import type { GameId } from "@/types/identity";

export interface CardsDragSelection {
	enabled: boolean;
	gameIds: GameId[];
	selectedIds: string[];
	onChange: (ids: string[]) => void;
}

// 检查鼠标路径而非包围矩形，快速斜划也不会选中路径两侧的卡片。
function crossesCard(
	x1: number,
	y1: number,
	x2: number,
	y2: number,
	rect: { left: number; top: number; right: number; bottom: number },
) {
	let enter = 0;
	let leave = 1;
	for (const [start, delta, min, max] of [
		[x1, x2 - x1, rect.left, rect.right],
		[y1, y2 - y1, rect.top, rect.bottom],
	]) {
		if (delta === 0) {
			if (start < min || start > max) return false;
		} else {
			const a = (min - start) / delta;
			const b = (max - start) / delta;
			enter = Math.max(enter, Math.min(a, b));
			leave = Math.min(leave, Math.max(a, b));
			if (enter > leave) return false;
		}
	}
	return true;
}

/** 单击沿用卡片自身行为；拖动时按起始卡片决定统一选中或取消。 */
export function CardsSelectionArea({
	selection,
	children,
}: {
	selection?: CardsDragSelection;
	children: ReactNode;
}) {
	const rootRef = useRef<HTMLDivElement>(null);
	const selectionRef = useRef(selection);
	useLayoutEffect(() => {
		selectionRef.current = selection;
	}, [selection]);
	useEffect(() => {
		const root = rootRef.current;
		if (!root || !selection?.enabled || !selection.gameIds.length) return;
		const surface = root.closest("main") ?? root;
		const allowedIds = new Set(selection.gameIds);
		let gesture: {
			pointerId: number;
			startId: GameId;
			x: number;
			y: number;
			dragging: boolean;
			selecting: boolean;
			ids: Set<string>;
			visited: Set<string>;
		} | null = null;
		let suppressClick = false;
		let frame = 0;
		const finish = () => {
			cancelAnimationFrame(frame);
			const current = gesture;
			gesture = null;
			if (current && surface.hasPointerCapture(current.pointerId))
				surface.releasePointerCapture(current.pointerId);
		};
		const apply = (id: string) => {
			if (!gesture || gesture.visited.has(id)) return false;
			gesture.visited.add(id);
			const changed = gesture.ids.has(id) !== gesture.selecting;
			if (gesture.selecting) gesture.ids.add(id);
			else gesture.ids.delete(id);
			return changed;
		};
		const paint = (x: number, y: number, connect: boolean) => {
			const current = gesture;
			if (!current) return;
			let changed = false;
			if (!current.dragging) {
				current.dragging = true;
				suppressClick = true;
				surface.setPointerCapture(current.pointerId);
				changed = apply(current.startId);
			}
			const viewport = surface.getBoundingClientRect();
			for (const card of root.querySelectorAll<HTMLElement>(
				"[data-card-game-id]",
			)) {
				const id = card.dataset.cardGameId ?? "";
				if (!allowedIds.has(id) || current.visited.has(id)) continue;
				const rect = card.getBoundingClientRect();
				const visible = {
					left: Math.max(rect.left, viewport.left + surface.clientLeft, 0),
					top: Math.max(rect.top, viewport.top + surface.clientTop, 0),
					right: Math.min(
						rect.right,
						viewport.left + surface.clientLeft + surface.clientWidth,
						window.innerWidth,
					),
					bottom: Math.min(
						rect.bottom,
						viewport.top + surface.clientTop + surface.clientHeight,
						window.innerHeight,
					),
				};
				if (
					visible.left < visible.right &&
					visible.top < visible.bottom &&
					crossesCard(
						connect ? current.x : x,
						connect ? current.y : y,
						x,
						y,
						visible,
					)
				)
					changed = apply(id) || changed;
			}
			current.x = x;
			current.y = y;
			if (changed) selectionRef.current?.onChange([...current.ids]);
		};
		const down = (event: PointerEvent) => {
			suppressClick = false;
			if (
				event.button !== 0 ||
				event.pointerType !== "mouse" ||
				!event.isPrimary
			)
				return;
			const card =
				event.target instanceof Element
					? event.target.closest<HTMLElement>("[data-card-game-id]")
					: null;
			if (!card || !root.contains(card)) return;
			const id = card.dataset.cardGameId ?? "";
			if (!allowedIds.has(id)) return;
			const ids = new Set(selectionRef.current?.selectedIds);
			gesture = {
				pointerId: event.pointerId,
				startId: id,
				x: event.clientX,
				y: event.clientY,
				dragging: false,
				selecting: !ids.has(id),
				ids,
				visited: new Set(),
			};
		};
		const move = (event: PointerEvent) => {
			if (!gesture || event.pointerId !== gesture.pointerId) return;
			if (!(event.buttons & 1)) {
				finish();
				return;
			}
			if (
				!gesture.dragging &&
				Math.hypot(event.clientX - gesture.x, event.clientY - gesture.y) < 4
			)
				return;
			event.preventDefault();
			paint(event.clientX, event.clientY, true);
		};
		const scroll = () => {
			if (!gesture) return;
			// 滚动后只命中鼠标实际所在卡片，等待虚拟列表更新，避免按旧坐标连线误选。
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(() => {
				if (gesture) paint(gesture.x, gesture.y, false);
			});
		};
		const click = (event: MouseEvent) => {
			if (!suppressClick || event.detail === 0) return;
			suppressClick = false;
			event.preventDefault();
			event.stopPropagation();
		};
		const observer = new MutationObserver(() => {
			if (gesture?.dragging) scroll();
		});
		observer.observe(root, { childList: true, subtree: true });
		surface.addEventListener("pointerdown", down);
		surface.addEventListener("click", click, true);
		surface.addEventListener("lostpointercapture", finish);
		surface.addEventListener("scroll", scroll);
		window.addEventListener("pointermove", move);
		window.addEventListener("pointerup", finish);
		window.addEventListener("pointercancel", finish);
		window.addEventListener("blur", finish);
		window.addEventListener("resize", finish);
		return () => {
			observer.disconnect();
			surface.removeEventListener("pointerdown", down);
			surface.removeEventListener("click", click, true);
			surface.removeEventListener("lostpointercapture", finish);
			surface.removeEventListener("scroll", scroll);
			window.removeEventListener("pointermove", move);
			window.removeEventListener("pointerup", finish);
			window.removeEventListener("pointercancel", finish);
			window.removeEventListener("blur", finish);
			window.removeEventListener("resize", finish);
			finish();
		};
	}, [selection?.enabled, selection?.gameIds]);
	return (
		<div
			ref={rootRef}
			className={`flex-1 min-h-0 min-w-0 ${selection?.enabled ? "select-none" : ""}`}
		>
			{children}
		</div>
	);
}
