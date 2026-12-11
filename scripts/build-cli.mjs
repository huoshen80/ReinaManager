import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const tauriDir = path.join(root, "src-tauri");

function run(command, args, options = {}) {
	const result = spawnSync(command, args, {
		cwd: tauriDir,
		encoding: "utf8",
		maxBuffer: 32 * 1024 * 1024,
		...options,
	});
	if (result.stderr) process.stderr.write(result.stderr);
	if (result.error) throw result.error;
	if (result.status !== 0) {
		// Cargo 的 JSON 输出仍需保留编译诊断，避免构建钩子只剩退出码。
		for (const line of result.stdout?.split("\n") ?? []) {
			try {
				const message = JSON.parse(line);
				if (message.reason === "compiler-message" && message.message.rendered) {
					process.stderr.write(message.message.rendered);
				}
			} catch {
				if (line) process.stderr.write(`${line}\n`);
			}
		}
		throw new Error(`${command} 执行失败，退出码 ${result.status}`);
	}
	return result.stdout;
}

try {
	const target =
		process.env.TAURI_ENV_TARGET_TRIPLE ||
		process.env.CARGO_BUILD_TARGET ||
		run("rustc", ["--print", "host-tuple"]).trim();
	// 打包时的调试优化配置独立于 Tauri 开发实例使用的数据目录。
	const development = process.argv.includes("--debug");
	const debug = development || process.env.TAURI_ENV_DEBUG === "true";
	const output = run("cargo", [
		"build",
		"--locked",
		"-p",
		"reinacli",
		"--target",
		target,
		...(debug ? [] : ["--release"]),
		...(development ? ["--features", "dev-client"] : []),
		"--message-format=json-render-diagnostics",
	]);
	// 使用 Cargo 报告的产物路径，兼容自定义 target-dir 和交叉编译。
	const artifact = output
		.trim()
		.split("\n")
		.filter(Boolean)
		.map((line) => JSON.parse(line))
		.find(
			(message) =>
				message.reason === "compiler-artifact" &&
				message.target.name === "reinacli" &&
				message.executable,
		);
	if (!artifact) throw new Error("Cargo 未返回 reinacli 可执行文件");
	const extension = target.includes("windows") ? ".exe" : "";
	const destination = path.join(
		tauriDir,
		"target",
		"cli",
		`reinacli-${target}${extension}`,
	);
	mkdirSync(path.dirname(destination), { recursive: true });
	copyFileSync(artifact.executable, destination);
	console.log(`已准备 reinacli：${destination}`);
} catch (error) {
	console.error(error instanceof Error ? error.message : error);
	process.exitCode = 1;
}
