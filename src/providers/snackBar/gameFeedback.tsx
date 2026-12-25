import Button from "@mui/material/Button";
import type { TFunction } from "i18next";
import type { NavigateFunction } from "react-router-dom";
import type { GameId } from "@/types/identity";
import { snackbar } from "./snackBar";

interface ShowGameAddedSuccessParams {
	gameId: GameId | null | undefined;
	navigate: NavigateFunction;
	t: TFunction;
}

export function showGameAddedSuccess({
	gameId,
	navigate,
	t,
}: ShowGameAddedSuccessParams) {
	if (!gameId) {
		return;
	}

	snackbar.success(t("components.Snackbar.gameAddedSuccess", "游戏添加成功"), {
		action: (
			<Button
				color="inherit"
				size="small"
				onClick={() => navigate(`/libraries/${gameId}`)}
			>
				{t("components.Snackbar.viewDetails", "查看详情")}
			</Button>
		),
	});
}
