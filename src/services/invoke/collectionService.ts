/**
 * @file 合集服务
 * @description 封装所有合集相关的后端调用
 */

import type {
	CollectionBackendSortField,
	CollectionCategory,
	CollectionDetails,
	CollectionGroup,
	CollectionGroupWithCount,
} from "@/types/collection";
import type { CollectionId, GameId } from "@/types/identity";
import { BaseService } from "./base";
import type { SortOrder } from "./types";

class CollectionService extends BaseService {
	async getCollection(id: CollectionId): Promise<CollectionDetails | null> {
		return this.invoke<CollectionDetails | null>("get_collection", { id });
	}

	/**
	 * 创建合集
	 */
	async createCollection(
		name: string,
		parentId: CollectionId | null = null,
		sortOrder: number = 0,
	): Promise<CollectionGroup> {
		return this.invoke<CollectionGroup>("create_collection", {
			name,
			parentId,
			sortOrder,
		});
	}

	/**
	 * 更新合集
	 */
	async updateCollection(
		id: CollectionId,
		name?: string,
		parentId?: CollectionId | null,
		sortOrder?: number,
	): Promise<CollectionGroup> {
		return this.invoke<CollectionGroup>("update_collection", {
			id,
			name: name || null,
			parentId: parentId !== undefined ? parentId : null,
			sortOrder: sortOrder ?? null,
		});
	}

	/**
	 * 删除合集
	 */
	async deleteCollection(id: CollectionId): Promise<number> {
		return this.invoke<number>("delete_collection", { id });
	}

	/**
	 * 从单个合集中批量移除游戏
	 */
	async removeGamesFromCollection(
		gameIds: GameId[],
		collectionId: CollectionId,
	): Promise<number> {
		return this.invoke<number>("remove_games_from_collection", {
			gameIds,
			collectionId,
		});
	}

	/**
	 * 获取合集中的所有游戏 ID
	 */
	async getGamesInCollection(collectionId: CollectionId): Promise<GameId[]> {
		return this.invoke<GameId[]>("get_games_in_collection", { collectionId });
	}

	/**
	 * 获取游戏所在的所有合集 ID
	 */
	async getGameCollectionIds(gameId: GameId): Promise<CollectionId[]> {
		return this.invoke<CollectionId[]>("get_game_collection_ids", { gameId });
	}

	/**
	 * 批量将多个游戏添加到多个合集
	 */
	async addGamesToCollections(
		gameIds: GameId[],
		collectionIds: CollectionId[],
	): Promise<void> {
		return this.invoke<void>("add_games_to_collections", {
			gameIds,
			collectionIds,
		});
	}

	/**
	 * 设置单个游戏所在的合集列表
	 */
	async setGameCollections(
		gameId: GameId,
		collectionIds: CollectionId[],
	): Promise<void> {
		return this.invoke<void>("set_game_collections", {
			gameId,
			collectionIds,
		});
	}

	/**
	 * 批量更新分类中的游戏列表
	 * 完全替换分类中的游戏
	 */
	async updateCategoryGames(
		gameIds: GameId[],
		collectionId: CollectionId,
	): Promise<void> {
		return this.invoke<void>("update_category_games", {
			gameIds,
			collectionId,
		});
	}

	/** 仅调整分类内的游戏顺序，不增删成员。 */
	async reorderCategoryGames(
		orderedGameIds: GameId[],
		collectionId: CollectionId,
	): Promise<void> {
		return this.invoke<void>("reorder_category_games", {
			orderedGameIds,
			collectionId,
		});
	}

	// ==================== 前端友好的组合 API ====================

	/**
	 * 获取分组中的游戏总数
	 */
	async countGamesInGroup(groupId: CollectionId): Promise<number> {
		return this.invoke<number>("count_games_in_group", { groupId });
	}

	/**
	 * 获取所有分组（不含分类）
	 */
	async getGroups(): Promise<CollectionGroup[]> {
		return this.invoke<CollectionGroup[]>("find_root_collections");
	}

	/**
	 * 获取所有分组及游戏数量
	 */
	async getGroupsWithCount(
		sortField?: CollectionBackendSortField,
		sortOrder?: SortOrder,
	): Promise<CollectionGroupWithCount[]> {
		return this.invoke<CollectionGroupWithCount[]>(
			"get_root_collections_with_count",
			{
				sortField: sortField ?? null,
				sortOrder: sortOrder ?? null,
			},
		);
	}

	/**
	 * 获取指定分组的分类列表（带游戏数量）
	 */
	async getCategoriesWithCount(
		groupId: CollectionId,
		sortField?: CollectionBackendSortField,
		sortOrder?: SortOrder,
	): Promise<CollectionCategory[]> {
		return this.invoke<CollectionCategory[]>("get_categories_with_count", {
			groupId,
			sortField: sortField ?? null,
			sortOrder: sortOrder ?? null,
		});
	}
}

// 导出单例
export const collectionService = new CollectionService();
