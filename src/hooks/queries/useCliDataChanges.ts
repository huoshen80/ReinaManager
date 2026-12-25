import { useQueryClient } from "@tanstack/react-query";
import { isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useEffect } from "react";
import { collectionService } from "@/services/invoke/collectionService";
import { settingsService } from "@/services/invoke/settingsService";
import { useStore } from "@/store/appStore";
import type { CollectionId } from "@/types/identity";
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
		let lastRevision = { games: 0, collections: 0, stats: 0 };
		let navigationChecked = false;
		let syncing = false;
		let pending = false;

		const synchronizeCollectionNavigation = async () => {
			const { currentGroupId, selectedCategory } = useStore.getState();
			if (!currentGroupId || currentGroupId.startsWith("default_")) return;
			const readCollection = (id: CollectionId) =>
				queryClient.fetchQuery({
					queryKey: collectionKeys.detail(id),
					queryFn: () => collectionService.getCollection(id),
				});
			const [group, category] = await Promise.all([
				readCollection(currentGroupId),
				selectedCategory?.type === "real"
					? readCollection(selectedCategory.id)
					: null,
			]);
			if (disposed) return;
			useStore.setState((state) => {
				// 等待查询期间用户可能已经切换页面，不能用旧选择覆盖新导航。
				if (
					state.currentGroupId !== currentGroupId ||
					state.selectedCategory !== selectedCategory
				)
					return state;
				if (category?.parent_id != null) {
					const parentId = category.parent_id;
					return parentId === currentGroupId
						? state
						: { currentGroupId: parentId };
				}
				if (!group) return { currentGroupId: null, selectedCategory: null };
				if (selectedCategory?.type === "real")
					return { selectedCategory: null };
				return state;
			});
		};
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
					const collectionsChanged =
						revision.collections !== lastRevision.collections;
					const queryKeys = [];
					if (revision.games !== lastRevision.games)
						queryKeys.push(gameKeys.all);
					if (collectionsChanged) queryKeys.push(collectionKeys.all);
					if (revision.stats !== lastRevision.stats) {
						queryKeys.push(statsKeys.all);
						if (revision.games === lastRevision.games)
							queryKeys.push([
								...gameKeys.idLists(),
								{ sortOption: "lastplayed" },
							]);
					}
					if (!queryKeys.length && navigationChecked) continue;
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
					if (disposed) return;
					// 后台换库会重启进程，修订号归零时仍需核对持久化的收藏位置。
					if (collectionsChanged || !navigationChecked) {
						await synchronizeCollectionNavigation();
						navigationChecked = true;
					}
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
