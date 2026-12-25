/**
 * @file 游戏统计服务
 * @description 封装所有游戏统计相关的后端调用
 */

import type {
	GameLastPlayed,
	GameSession,
	GameStatistics,
	SessionSummary,
	StatisticsDistribution,
} from "@/types";
import type { GameId, SessionId } from "@/types/identity";
import { BaseService } from "./base";

export interface LaunchPathIssue {
	kind:
		| "directory_missing"
		| "directory_not_directory"
		| "executable_missing"
		| "executable_not_file";
	path: string;
}

export type LaunchGameResult =
	| { status: "tracking"; message: string; process_id?: number }
	| { status: "failed"; message: string; path_issue?: LaunchPathIssue };

export interface StopGameResult {
	success: boolean;
	message: string;
	terminated_count: number;
}

export interface RunningGame {
	game_id: GameId;
	start_time: number;
	total_seconds: number;
	time_tracking_mode: "playtime" | "elapsed";
}

class StatsService extends BaseService {
	runningGames() {
		return this.invoke<RunningGame[]>("running_games");
	}

	/**
	 * 启动游戏并开始监控
	 */
	async launchGame(
		gameId: GameId,
		args: string[] = [],
		timeTrackingMode: "playtime" | "elapsed",
	): Promise<LaunchGameResult> {
		return this.invoke<LaunchGameResult>("launch_game", {
			gameId,
			args,
			timeTrackingMode,
		});
	}

	/**
	 * 停止游戏监控
	 */
	async stopGame(gameId: GameId): Promise<StopGameResult> {
		return this.invoke<StopGameResult>("stop_game", {
			gameId,
		});
	}

	/**
	 * 手动创建游戏会话
	 */
	async createManualGameSession(
		gameId: GameId,
		startTime: number,
		duration: number,
	): Promise<SessionId> {
		return this.invoke<SessionId>("create_manual_game_session", {
			gameId,
			startTime,
			duration,
		});
	}

	/**
	 * 获取游戏会话历史
	 */
	async getGameSessions(
		gameId: GameId,
		limit: number = 10,
		offset: number = 0,
	): Promise<GameSession[]> {
		return this.invoke<GameSession[]>("get_game_sessions", {
			gameId,
			limit,
			offset,
		});
	}

	/**
	 * 获取指定游戏范围内的全局最近会话
	 */
	async getRecentSessionsForAll(
		gameIds: GameId[],
		limit: number = 10,
		offset: number = 0,
	): Promise<GameSession[]> {
		return this.invoke<GameSession[]>("get_recent_sessions_for_all", {
			gameIds,
			limit,
			offset,
		});
	}

	// 暂时无用
	/**
	 * 删除游戏会话
	 */
	async deleteGameSession(sessionId: SessionId): Promise<GameId> {
		return this.invoke<GameId>("delete_game_session", { sessionId });
	}

	/**
	 * 获取游戏统计信息
	 */
	async getGameStatistics(gameId: GameId): Promise<GameStatistics | null> {
		return this.invoke<GameStatistics | null>("get_game_statistics", {
			gameId,
		});
	}

	/**
	 * 获取所有游戏统计信息
	 */
	async getAllGameStatistics(): Promise<GameStatistics[]> {
		return this.invoke<GameStatistics[]>("get_all_game_statistics");
	}

	/**
	 * 获取所有游戏的最近游玩时间
	 */
	async getAllGameLastPlayed(): Promise<GameLastPlayed[]> {
		return this.invoke<GameLastPlayed[]>("get_all_game_last_played");
	}

	/**
	 * 获取指定游戏和日期范围内的游玩时段分布
	 */
	async getStatisticsDistribution(
		gameIds: GameId[],
		startDate: string,
		endDate: string,
	): Promise<StatisticsDistribution> {
		return this.invoke<StatisticsDistribution>("get_statistics_distribution", {
			gameIds,
			startDate,
			endDate,
		});
	}
	async getSessionSummary(
		gameIds: GameId[],
		startDate: string,
		endDate: string,
	) {
		return this.invoke<SessionSummary>("get_session_summary", {
			gameIds,
			startDate,
			endDate,
		});
	}
}

// 导出单例
export const statsService = new StatsService();
