/**
 * @file 游戏数据服务
 * @description 封装所有游戏相关的后端调用
 *
 * 重构说明:
 * - 采用聚合架构，元数据分离为 game_sources 表管理
 * - 使用 DTO 模式区分读取、插入、更新操作
 * - InsertGameParams: 新增游戏
 * - UpdateGameParams: 更新游戏（支持三态逻辑）
 * - FullGameData: 读取游戏数据
 */

import type {
	BatchOperationResult,
	FullGameData,
	InsertGameParams,
	UpdateGameParams,
} from "@/types";
import type { GameId } from "@/types/identity";
import { BaseService } from "./base";
import type { GameType, SortOption, SortOrder } from "./types";

type WireBatchOperationResult = Omit<BatchOperationResult, "games"> & {
	games: FullGameData[];
};

class GameService extends BaseService {
	/**
	 * 插入游戏数据（聚合架构）
	 * @param game 插入参数（不含 id 和时间戳）
	 */
	async insertGame(game: InsertGameParams): Promise<FullGameData> {
		return this.invoke<FullGameData>("insert_game", {
			game,
		});
	}

	/**
	 * 批量插入游戏数据
	 */
	async insertGamesBatch(
		games: InsertGameParams[],
	): Promise<BatchOperationResult> {
		const result = await this.invoke<WireBatchOperationResult>(
			"insert_games_batch",
			{ games },
		);
		return result;
	}

	/**
	 * 根据 ID 查询游戏数据
	 */
	async getGameById(id: GameId): Promise<FullGameData | null> {
		return this.invoke<FullGameData | null>("find_game_by_id", {
			id,
		});
	}

	/**
	 * 获取所有游戏数据，支持按类型筛选和排序
	 */
	async getAllGames(
		gameType: GameType = "all",
		sortOption: SortOption = "addtime",
		sortOrder: SortOrder = "asc",
	): Promise<FullGameData[]> {
		return this.invoke<FullGameData[]>("find_all_games", {
			gameType,
			sortOption,
			sortOrder,
		});
	}

	/**
	 * 只返回排序/筛选后的游戏 ID 列表
	 *
	 * 前端已缓存完整游戏数据，切换排序/筛选时只需传输 ID 数组。
	 */
	async getGameIds(
		gameType: GameType = "all",
		sortOption: SortOption = "addtime",
		sortOrder: SortOrder = "asc",
	): Promise<GameId[]> {
		return this.invoke<GameId[]>("find_game_ids", {
			gameType,
			sortOption,
			sortOrder,
		});
	}

	/**
	 * 更新游戏数据（聚合架构）
	 *
	 * 支持三态逻辑：
	 * - undefined: 不修改
	 * - null: 清空字段
	 * - 具体值: 更新为新值
	 *
	 * @param gameId 游戏 ID
	 * @param updates 更新参数
	 */
	async updateGame(
		gameId: GameId,
		updates: UpdateGameParams,
	): Promise<FullGameData> {
		return this.invoke<FullGameData>("update_game", {
			gameId,
			updates,
		});
	}

	/**
	 * 删除游戏
	 */
	async deleteGame(id: GameId): Promise<number> {
		return this.invoke<number>("delete_game", { id });
	}

	/**
	 * 批量删除游戏
	 */
	async deleteGames(ids: GameId[]): Promise<number> {
		return this.invoke<number>("delete_games_batch", { ids });
	}

	/**
	 * 获取游戏总数
	 */
	async countGames(): Promise<number> {
		return this.invoke<number>("count_games");
	}

	/**
	 * 获取指定 source 的游戏绑定
	 */
	async getSourceBindings(source: string): Promise<Array<[GameId, string]>> {
		return this.invoke<Array<[GameId, string]>>("get_source_bindings", {
			source,
		});
	}

	/**
	 * 获取所有游戏的 BGM ID 列表
	 * @returns 返回 [id, bgm_id] 的数组，只包含有 BGM ID 的游戏
	 */
	async getAllBgmIds(): Promise<Array<[GameId, string]>> {
		return this.getSourceBindings("bgm");
	}

	/**
	 * 获取所有游戏的 VNDB ID 列表
	 * @returns 返回 [id, vndb_id] 的数组，只包含有 VNDB ID 的游戏
	 */
	async getAllVndbIds(): Promise<Array<[GameId, string]>> {
		return this.getSourceBindings("vndb");
	}

	/**
	 * 批量更新游戏数据
	 *
	 * 使用单个事务处理所有更新操作，性能远优于逐个更新
	 *
	 * @param updates 更新列表 [[gameId, updates], ...]
	 * @returns 返回更新后的完整游戏数据
	 */
	async updateBatch(
		updates: Array<[GameId, UpdateGameParams]>,
	): Promise<FullGameData[]> {
		return this.invoke<FullGameData[]>("update_games_batch", {
			updates,
		});
	}
}

// 导出单例
export const gameService = new GameService();
