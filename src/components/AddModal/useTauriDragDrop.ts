/**
 * @file AddModal Tauri 拖放 Hook
 * @description 监听 Tauri 窗口拖拽，并将一次事件中的完整路径批次交给业务层。
 */

import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef, useState } from "react";

interface UseTauriDragDropOptions {
	onPathsDropped?: (paths: string[]) => void;
	enabled?: boolean;
	priority?: number;
}

// 原生窗口拖拽事件没有 DOM 目标，多个常驻入口同时监听时必须只允许当前界面消费。
const activeClaims = new Map<symbol, number>();

function isDragDropOwner(instance: symbol) {
	let owner: symbol | null = null;
	let highestPriority = Number.NEGATIVE_INFINITY;
	for (const [candidate, priority] of activeClaims) {
		if (priority >= highestPriority) {
			highestPriority = priority;
			owner = candidate;
		}
	}
	return owner === instance;
}

export const useTauriDragDrop = ({
	onPathsDropped,
	enabled = true,
	priority = 0,
}: UseTauriDragDropOptions = {}) => {
	const [isDragging, setIsDragging] = useState(false);

	const instanceRef = useRef(Symbol("drag-drop-consumer"));
	const callbackRef = useRef(onPathsDropped);
	const lastDropRef = useRef<{ signature: string; time: number } | null>(null);

	useEffect(() => {
		callbackRef.current = onPathsDropped;
	}, [onPathsDropped]);

	useEffect(() => {
		if (!enabled) return;
		if (!isTauri()) return;

		const instance = instanceRef.current;
		activeClaims.set(instance, priority);
		let isMounted = true;
		let unlistenEnter: () => void;
		let unlistenLeave: () => void;
		let unlistenDrop: () => void;

		const setupListeners = async () => {
			const appWindow = getCurrentWindow();

			const uEnter = await appWindow.listen("tauri://drag-enter", () => {
				if (isMounted && isDragDropOwner(instance)) setIsDragging(true);
			});
			if (!isMounted) {
				uEnter();
				return;
			}
			unlistenEnter = uEnter;

			const uLeave = await appWindow.listen("tauri://drag-leave", () => {
				if (isMounted && isDragDropOwner(instance)) setIsDragging(false);
			});
			if (!isMounted) {
				uLeave();
				return;
			}
			unlistenLeave = uLeave;

			const uDrop = await appWindow.listen<{ paths: string[] }>(
				"tauri://drag-drop",
				(event) => {
					if (!isMounted || !isDragDropOwner(instance)) return;
					setIsDragging(false);
					const paths = event.payload?.paths ?? [];
					if (paths.length === 0) return;

					const now = Date.now();
					const signature = paths.join("\u0000");
					const lastDrop = lastDropRef.current;
					if (lastDrop?.signature === signature && now - lastDrop.time < 800) {
						return;
					}

					lastDropRef.current = { signature, time: now };
					callbackRef.current?.(paths);
				},
			);
			if (!isMounted) {
				uDrop();
				return;
			}
			unlistenDrop = uDrop;
		};

		setupListeners();

		return () => {
			isMounted = false;
			activeClaims.delete(instance);
			setIsDragging(false);
			if (unlistenEnter) unlistenEnter();
			if (unlistenLeave) unlistenLeave();
			if (unlistenDrop) unlistenDrop();
		};
	}, [enabled, priority]);
	return { isDragging };
};
