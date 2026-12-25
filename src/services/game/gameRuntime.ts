import { statsService } from "@/services/invoke";
import type { LaunchGameResult } from "@/services/invoke/statsService";
import type { StopGameResult, TimeTrackingMode } from "@/types";
import type { GameId } from "@/types/identity";
import { toError } from "@/utils/errors";

export async function launchGameWithTracking(
	gameId: GameId,
	timeTrackingMode: TimeTrackingMode,
	args?: string[],
): Promise<LaunchGameResult> {
	try {
		return await statsService.launchGame(gameId, args || [], timeTrackingMode);
	} catch (error) {
		throw toError(error, "Failed to launch game");
	}
}

export async function stopGameWithTracking(
	gameId: GameId,
): Promise<StopGameResult> {
	try {
		return await statsService.stopGame(gameId);
	} catch (error) {
		throw toError(error, "Failed to stop game");
	}
}
