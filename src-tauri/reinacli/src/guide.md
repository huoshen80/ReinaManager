# ReinaCLI Agent Guide

Use `reinacli help` or `reinacli help <command> [subcommand]` for syntax. Help and this guide work offline. Other commands connect to the local app and can start it in the background. Add `--dev` only for the development library.

## Read the library

- Add `--json` for scripts. Read results from stdout. Errors on stderr include `status`, `code` and `message`. Exit 0 indicates success, 1 indicates a runtime error or partial import failure, and 2 indicates a usage error.
- Find local IDs with `reinacli games list --query "title" --json`. Follow `next_offset` using the same filters and `--offset`. Use `--all` for small libraries. Repeated `--status` values match any selected status. Repeated `--tag` values must all match.
- Use `games get <game-id>` for details and `games bindings vndb` for pairs of local and external IDs. Keep paths, reviews and other private data out of shared output.
- Inspect `collections list`, then `collections list --parent-id <group-id>` and `collections games <category-id>`. Games belong to categories.
- Inspect available local games with `scan <directory>` or `steam --exclude-existing`. Check backups with `savedata <game-id>`. These reads do not import, launch, back up or restore anything.

## Playtime

- Use `stats summary`, `stats game <game-id>`, `stats recent` and `stats sessions <game-id>`. Page through sessions with `--limit` and `--offset`.
- For example, `stats distribution --start-date 2026-01-01 --end-date 2026-01-31` groups minutes by local session start hour and weekday (Sunday first). Both dates are inclusive. Repeat `--game-id` to narrow the selection.
- For requested corrections use `stats add-session <game-id> --start-time <unix-seconds> --duration <minutes>` or `stats delete-session <session-id>`. Verify the session ID before deleting.

## Change local data

- Use `games create --file game.json` with a UTF-8 object such as `{"custom_data":{"name":"Game title"}}`. Use `games import --file games.json` for an array. Inspect each result before retrying a partial import.
- Use `games update <game-id> --file patch.json` to patch fields. Omitted custom fields are preserved. Supply an entire array when changing tags. Changes are local and do not trigger online metadata lookup or cloud synchronization.
- Prefer `collections add` and `collections remove` for incremental membership changes. Re-read membership before `collections set-games`, `games set-collections` or `collections reorder`. The first two replace the entire set and an empty set clears all memberships. Reordering requires every current game ID exactly once.
- Verify each write by reading back the target. After a timeout or disconnect, check current state before retrying.
