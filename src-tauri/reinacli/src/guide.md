# ReinaCLI Agent Guide

## Getting started

- Run `reinacli help` to list commands. Run `reinacli help <command> [subcommand]` or add `--help` for exact syntax. Help and this guide work without ReinaManager.
- Use `--json` for business commands. Exit 0 means success. Exit 1 means execution failed or a bulk import had failures. Exit 2 means invalid command-line arguments. Read results and partial import reports from stdout. Errors on stderr provide `status`, `code`, and `message`.

## Find a game and preview metadata

Replace `<game-name>` with the title you want to search. The online examples use VNDB. Fill in ID placeholders with the IDs returned by your own queries.

1. Run `reinacli games list --query "<game-name>" --json` to find a local game. Use the returned game ID. For a long list, keep the filters and follow `next_offset` with `--offset`.
2. Run `reinacli search "<game-name>" --source vndb --limit 5 --json` to find online candidates. Omitting `--source` uses the configured Mixed sources. Inspect both `candidates` and `failed_sources`. A failed source leaves its results unknown.
3. Run `reinacli search --source vndb --id <external-id> --json` to preview the selected work. Both search forms leave the library unchanged. Keep the source and its external ID together. Local game IDs identify different records.

## Apply a requested change

- Match an existing game with `reinacli metadata match <game-id> --source vndb --id <external-id> --json`. It writes the selected source and makes it the display source while preserving other sources, custom fields, and local paths. A failed match reports an error. For a custom-only entry, explicitly use `games create --file game.json` with an object such as `{"custom_data":{"name":"Game title"}}`.
- Use `games get <game-id>` to inspect a record, `games update <game-id> --file changes.json` for a field patch, and `games import --file games.json` for a JSON array. Inspect imported items individually before retrying any failed item. Keep local paths and other private fields out of shared output.
- Use `collections list` and `collections games <category-id>` to inspect groups, categories, and membership. Use `collections add` or `collections remove` for incremental membership changes. Re-read membership before using `collections set-games`, `games set-collections`, or `collections reorder`. The first two replace the full membership list, and `reorder` requires every current game ID.
- Read back the target after a write. If a write times out or disconnects, inspect the current state before deciding whether to retry.
