## Games and JSON fields

Find the local game first. `games list` searches custom names, aliases and provider titles. Use `games get` to check the edition, path, raw `sources` and `custom_data`. Never send the entire read result back as a patch.

```text
reinacli games list --query "CLANNAD" --json
reinacli games list --status wish --status playing --tag "Story" --tag "Mystery" --sort lastplayed --order desc --json
reinacli games list --group 8 --type local --nsfw false --limit 20 --offset 0 --json
reinacli games list --collection 9 --sort manual --all --json
reinacli games get 123 --json
```

Repeated statuses match any, repeated tags must all match. Tags match whole names ignoring case and surrounding whitespace. Tags and NSFW use the current display data. Combine independent filters, but choose either a group or a category. Manual order requires a category. Other sorts include `namesort`, `userratingrank`, `bgmrank` and `vndbrank`. Sorting a query never saves the order.

The default page has 20 games in ascending ID order. Keep filters and sorting fixed and pass `next_offset` as `--offset` until there is no next page. Use `--limit` from 1 to 100. For small results use `--all` or `--limit 0` without an offset.

### Create or edit

`reinacli games create --file game.json --json` takes one object. Supply a nonblank custom name or source records. A minimal custom game is `{"custom_data":{"name":"Game title"}}`. See `reinacli guide import` for installed games.

`reinacli games update 123 --file patch.json --json` accepts a nonempty patch. For example, mark a game played and rate it without changing the title or tags.

```json
{"clear":2,"custom_data":{"user_rating":8.5,"user_review":"Really enjoyed it."}}
```

| Field | Value and behavior |
| --- | --- |
| `clear` | Integer status. 1 wish (default), 2 played, 3 playing, 4 on-hold, 5 dropped. Use the words with `--status` and numbers in JSON. |
| `id_type` | Display mode. Defaults to `custom` on create. Use a provider key for a single source or `mixed` for combined data. |
| `date`, `savepath` | Date string and save directory string. |
| `localpath`, `executable` | Game directory and executable filename. Use absolute directories. |
| `launch_type`, `steam_launch_id` | `local` (default) or `steam`. Steam requires a positive decimal ID string. To switch back send `{"launch_type":"local","steam_launch_id":null}` with the local path and filename. |
| `le_launch`, `magpie` | Integer switches (0 off, 1 on). Omit on create for app defaults. |
| `autosave`, `maxbackups` | Update only. Use 0 or 1 for automatic backups and a retention count of at least 1. Create and import reject both fields. |
| `custom_data` | Object of overrides, described below. |
| `sources` | Create with source records. On update this selects the separate metadata draft format. See `reinacli guide metadata`. |
| `upsert_sources`, `remove_sources` | Patch only. Array of source records to write or array of source keys to remove explicitly. |
| `custom_cover_path`, `refresh_source_covers` | Patch only. Relative image paths resolve from the CLI working directory for both files and stdin. Use null to remove the custom cover. Boolean refresh flag for full source data being written. |

Omit fields to keep them. Use `null` only for deliberate clears of nullable fields such as `savepath`. Unknown keys are rejected. Keep derived fields such as `display`, `cloud_covers` and `custom_cover` out of writes.

Source records accept only `source`, `external_id` and `data`. In `upsert_sources`, omit `external_id` to keep the current binding or set it to `null` to unlink it. Blank IDs are invalid. Unlinking alone keeps the saved snapshot and requires one to exist. An ID alone only fills a missing source. To replace an existing ID, include a full `data` snapshot. This object replaces the previous snapshot and may contain provider-specific fields.

### Custom overrides

Patch individual keys inside `custom_data`. Set one key to `null` to remove that override, e.g. `{"custom_data":{"name":null}}`. A whole null or empty `custom_data` patch is invalid.

- `name`, `developer` are strings up to 1,000 characters. `summary`, `user_review` allow 16,000.
- `user_rating` is a number on a 0–10 scale. `nsfw` is a boolean. `cover_source` selects a provider key for the Mixed cover.
- `tags` and `aliases` each replace the entire custom array (up to 100 strings, each up to 1,000 characters). To append a tag, merge it with existing custom tags, deduplicate and send the full array, e.g. `{"custom_data":{"tags":["Story","Mystery"]}}`. Avoid copying merged display tags into overrides.

Verify changes with `games get`. Only for requested removal, `reinacli games delete 123 456` deletes library records and associated covers, leaving installation directories intact. Check IDs first and verify removal with `games list`.
