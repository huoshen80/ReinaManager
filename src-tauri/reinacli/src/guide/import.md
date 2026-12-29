## Import installed games

### Discover and identify

```text
reinacli scan "D:\Games" --max-depth 3 --json
reinacli scan "D:\Games" --scan-mode first_level_directory --scan-executables --json
reinacli steam --exclude-existing --json
reinacli steam --shortcut "Game.url" --json
```

These scans do not write or launch. Directory scans skip known games. The default executable scan accepts depth 2–5. Use first-level mode for one folder per title. Add `--scan-executables` to inspect launch candidates. Resolve relative scan paths from the caller's working directory.

`scan --json` returns an array of objects with `name`, `path` and `executables`. Count the array directly. `steam --json` returns an object with `targets` and `warnings`. Use `metadata compose` for matched records and keep the original provider data unchanged.

1. For each directory result, use `name` as a search hint, `path` as `localpath` and one confirmed entry from `executables` as `executable`. An empty list or several possible launchers may require user input. Never run files to identify them.
2. For Steam inspect both `targets` and `warnings`. Copy the selected target's `steam_launch_id` as a string and set `launch_type` to `steam`. Keep optional `localpath` and `executable` when available. For `.url` or `.desktop`, use `steam --shortcut <file>` to resolve one installed target. When `steam_app_id` is present, pass it to `search --steam-app-id` with the original title. Non-Steam shortcuts only have a launch ID and use title search. Keep `steam_app_id` out of the import payload.
3. Check `games list --query "Title"` and `games get` for the same installation or edition. For online matching follow `reinacli guide metadata`. Check `games bindings` for each provider and deduplicate within the batch too. Ask about ambiguous editions. If already present, skip or patch only the requested fields.
4. To import matched games, combine the launch fields with the draft's `id_type` and `sources`. Avoid a custom name if the provider should control the title. If custom entries are wanted, use the following shapes with real paths and IDs.

```json
[
  {"custom_data":{"name":"Local title"},"localpath":"D:\\Games\\Example","executable":"Game.exe"},
  {"custom_data":{"name":"Steam title"},"launch_type":"steam","steam_launch_id":"12345"}
]
```

### Write and reconcile

Use `reinacli games create --file game.json --json` for one object or `reinacli games import --file games.json --json` for an array of 1–100 objects. Neither command performs online matching. Each source record requires a nonblank `external_id`.

An invalid input object can reject the whole request before insertion. During insertion individual items can fail. Even on exit 1, inspect the import summary on stdout for `total`, `success`, `failed`, `ids` and `errors`. Match each error's zero-based `index` and `message` to the original array. Successful IDs exclude failures. Read successful entries with `games get`, check paths and source IDs, then rescan. Retry only confirmed missing items. Report imported, skipped, ambiguous and failed titles separately.
