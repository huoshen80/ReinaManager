import { useQueryClient } from "@tanstack/react-query";
import { isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useEffect } from "react";
import { settingsService } from "@/services/invoke/settingsService";
import { collectionKeys } from "./useCollections";
import { gameKeys } from "./useGames";
import { statsKeys } from "./useStats";

/** CLI 写入不经过前端 mutation，必须主动刷新其影响的本地事实缓存。 */
export function useCliDataChanges() {
	const queryClient = useQueryClient();

	useEffect(() => {
		if (!isTauri()) return;
		let disposed = false;
		let unlisten: UnlistenFn | undefined;
		let lastRevision = 0;
		let syncing = false;
		let pending = false;
		const queryKeys = [gameKeys.all, collectionKeys.all, statsKeys.all];
		const synchronize = async () => {
			pending = true;
			if (disposed || syncing) return;
			syncing = true;
			try {
				// 聚焦只查轻量版本号；同步期间的新事件留到下一轮，避免重复重读全库。
				while (pending && !disposed) {
					pending = false;
					const revision = await settingsService.getCliRevision();
					if (disposed) return;
					if (revision === lastRevision) continue;
					// 先阻止写入前发出的查询覆盖新数据，再让完整聚合及其派生列表重读。
					await Promise.all(
						queryKeys.map((queryKey) =>
							queryClient.cancelQueries({ queryKey }),
						),
					);
					if (disposed) return;
					await Promise.all(
						queryKeys.map((queryKey) =>
							queryClient.invalidateQueries(
								{ queryKey },
								{ throwOnError: true },
							),
						),
					);
					lastRevision = revision;
				}
			} catch (error) {
				console.error("刷新 CLI 修改后的游戏库失败:", error);
			} finally {
				syncing = false;
				if (pending && !disposed) void synchronize();
			}
		};
		const onFocus = () => void synchronize();
		const onVisibilityChange = () => {
			if (document.visibilityState === "visible") void synchronize();
		};

		void listen("cli-data-changed", () => void synchronize())
			.then((stop) => {
				if (disposed) {
					stop();
					return;
				}
				unlisten = stop;
				// 检查注册监听前的修改；没有发生过 CLI 写入时不触发全库刷新。
				void synchronize();
			})
			.catch((error) => console.error("监听 CLI 游戏库修改失败:", error));
		window.addEventListener("focus", onFocus);
		document.addEventListener("visibilitychange", onVisibilityChange);
		return () => {
			disposed = true;
			unlisten?.();
			window.removeEventListener("focus", onFocus);
			document.removeEventListener("visibilitychange", onVisibilityChange);
		};
	}, [queryClient]);
}
