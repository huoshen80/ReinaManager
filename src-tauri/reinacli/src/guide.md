# ReinaCLI Agent Guide

Use `reinacli help` or `reinacli help <command> [subcommand]` for syntax. Help and this guide work offline. Only `app status` and `app quit` probe the existing instance without starting it. Other commands can start the app in the background. Add `--dev` only for the development library.

## Read the library

- Add `--json` for scripts. Read results from stdout. Errors on stderr include `status`, `code` and `message`. Exit 0 indicates success, 1 indicates a runtime error or partial import failure, and 2 indicates a usage error.
- Find local IDs with `reinacli games list --query "title" --json`. Follow `next_offset` using the same filters and `--offset`. Use `--all` for small libraries. Repeated `--status` values match any selected status. Repeated `--tag` values must all match.
- Use `games get <game-id>` for details and `games bindings vndb` for pairs of local and external IDs. Keep paths, reviews and other private data out of shared output.
- Inspect `collections list`, then `collections list --parent-id <group-id>` and `collections games <category-id>`. Games belong to categories.
- Inspect available local games with `scan <directory>` or `steam --exclude-existing`. Check backups with `savedata <game-id>`. These reads do not import, launch, back up or restore anything.

## Find a game and preview metadata

Replace `<game-name>` with the title you want to search. The online examples use VNDB. Fill in ID placeholders with the IDs returned by your own queries.

1. Run `reinacli games list --query "<game-name>" --json` to find a local game. Use the returned game ID. For a long list, keep the filters and follow `next_offset` with `--offset`.
2. Run `reinacli search "<game-name>" --source vndb --limit 5 --json` to find online candidates. Omit source flags for the configured Mixed sources or use `--sources bgm,vndb` for 2–4 distinct sources in one name search. Inspect both `candidates` and `failed_sources`. A failed source leaves its results unknown.
   Search and preview accept `--language` (zh-CN, zh-TW, en-US, ja-JP) and `--spoiler-level` (0–2) where supported by the provider. They never change saved preferences.
3. Confirm the work and edition before selecting a candidate. Keep its `source` and `external_id` together. Local game IDs identify different records. For Mixed results, decide separately for each selected source.
   - For `bgm` and `vndb`, reuse the selected candidate when it contains the data you need. Skip the detail request. Convert the flat candidate to a draft by moving all fields except `source` and `external_id` into `data`. For example, in JavaScript:

     ```js
     const { source, external_id, ...data } = candidate;
     const draft = { id_type: source, sources: [{ source, external_id, data }] };
     ```

   - For `hikarinagi`, `ymgal`, `kun`, `dlsite`, `erogamescape`, or missing fields, fetch the selected detail once with `reinacli metadata get --source <source> --id <external-id> --json`. Repeat any language or spoiler overrides. The result is already a draft.

- Save the draft as UTF-8 JSON and use `reinacli games update <game-id> --file draft.json --json` or pass it on stdin with `--file -`. Do not pass the search response or a flat candidate directly. This replaces the main source data and selects it for display. ID-only references, other sources, custom fields and local paths are left untouched. Use an explicit `upsert_sources` patch for multiple sources.

## Combine metadata without fetching twice

Read `games get <game-id> --json` and use its raw `sources`, not `display`. Check `games bindings <source> --json` for each selected source. Skip and report a conflicting external ID on the target or a binding to another game. Recheck before writing if the lookup took time.

- **Fill missing linked sources.** Fetch a Kun or Hikarinagi detail once. In `sources`, entries with `data: null` are references, not full metadata. Only enabled Mixed references are returned. For each missing, unambiguous reference, run `metadata get --source <source> --id <external-id> --json` once. Follow one hop only. Keep existing complete records. A missing reference does not imply deletion.
- **Combine selected sources.** For each confirmed draft, take only the record matching its `id_type` with a nonempty data object. Keep one record per source. For Mixed display, combine at least two confirmed sources (including existing ones). For a new game use `games create` with `{ id_type: "mixed", sources: records }`.
- **Refresh existing data.** Fetch by the stored source and external ID. Skip failed or mismatched results. Keep the current display mode by omitting `id_type` from the patch. Passing a single draft directly would switch display to that source.

For an existing game, build one patch from the complete records to change. Never send empty replacements or `remove_sources` for failed lookups. If none succeeded, report the failures without writing.

```js
const patch = { upsert_sources: records };
if (switchToMixed) patch.id_type = "mixed";
```

Serialize the patch as UTF-8 JSON. Run `reinacli games update <game-id> --file patch.json --json` once and check the returned source IDs and display mode. Both input and encoded request must fit within 8 MiB.

## Run games and manage library backups

- Check `app status --json` before restore. A hidden tray window still has `gui: true`. If authorized to close the app, use `app quit` and wait for success. It exits the whole instance, including the GUI, and refuses while games or installation jobs are active. Use `app status` to recheck without starting the host.
- On `manual_recovery_required`, report all paths before quitting. Only `app status` and `app quit` remain available. The user must restore the files manually after quitting and before restarting the host.

- Use `games running --json` to check sessions tracked by this instance. `games launch <game-id>` tracks active time by default. Add `--elapsed` for wall time. Only use `games stop <game-id>` when termination was requested. Unsaved progress can be lost. Recheck after session settlement.
- `database backup --json` returns the archive path. This includes the library and custom covers, not saved games. Restore only a user-selected backup with explicit authorization to replace the library. `database restore "<path>" --confirm` requires an idle headless instance. A .7z package also replaces custom covers. A .db file replaces only the database. On success the host exits and the next command can start it again. On recovery errors report the preserved paths and do not retry.

## Playtime

- Use `stats summary`, `stats game <game-id>`, `stats recent` and `stats sessions <game-id>`. Page through sessions with `--limit` and `--offset`.
- For example, `stats distribution --start-date 2026-01-01 --end-date 2026-01-31` groups minutes by local session start hour and weekday (Sunday first). Both dates are inclusive. Repeat `--game-id` to narrow the selection.
- For requested corrections use `stats add-session <game-id> --start-time <unix-seconds> --duration <minutes>` or `stats delete-session <session-id>`. Verify the session ID before deleting.

## Change local data

- Use `games create --file game.json` with a UTF-8 object such as `{"custom_data":{"name":"Game title"}}`. Use `games import --file games.json` for an array. Inspect each result before retrying a partial import.
- Use `games update <game-id> --file patch.json` to patch fields. Omitted custom fields are preserved. Supply an entire array when changing tags. Changes are local and do not trigger online metadata lookup or cloud synchronization.
- Prefer `collections add` and `collections remove` for incremental membership changes. Re-read membership before `collections set-games`, `games set-collections` or `collections reorder`. The first two replace the entire set and an empty set clears all memberships. Reordering requires every current game ID exactly once.
- Verify each write by reading back the target. After a timeout or disconnect, check current state before retrying.
