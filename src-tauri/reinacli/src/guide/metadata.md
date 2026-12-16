## Find a game and preview metadata

`search` and `metadata search` perform the same name lookup. For a confirmed ID, `search --source vndb --id v4` previews the same draft as `metadata get --source vndb --id v4`. Both are read-only. A numeric name without `--id` is still a keyword.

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

### Combine metadata without fetching twice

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

### Apply once and verify

Each record uses `source` (provider key), `external_id` (string) and `data` (provider object or null). Preserve provider-specific fields. An ID-only upsert can fill a missing binding but cannot overwrite an existing record. A full object replaces that provider's data. Use `remove_sources` only for deliberate removal, for example `{"remove_sources":["kun"]}` after checking the display mode.

A draft containing `sources` is a special update input. Do not mix it with local edits. For a combined patch use `upsert_sources`. For new games use `games create` as described in `reinacli guide import`. Neither write makes another metadata lookup. Read back `games get` to verify source IDs, data, display mode and any custom overrides. Report skipped conflicts and failed providers.
