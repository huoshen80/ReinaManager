## Find a game and preview metadata

`search` and `metadata search` perform the same name lookup. For a confirmed ID, `search --source vndb --id v4` previews the same draft as `metadata get --source vndb --id v4`. Both are read-only. A numeric name without `--id` is still a keyword.

For Steam games use `reinacli search "STEINS;GATE" --steam-app-id 412830 --sources hikarinagi,kun --json`. Both search commands use the title for other providers and as a fallback on misses. Check each hit's `steam_match` field. Only `exact` indicates a unique match. For `candidate`, confirm the edition even if only one remains. Steam matches bypass the title limit. An absent field indicates a title match.

Replace `<game-name>` with the title you want to search. The online examples use VNDB. Fill in ID placeholders with the IDs returned by your own queries.

1. Run `reinacli games list --query "<game-name>" --json` to find a local game. Use the returned game ID. For a long list, keep the filters and follow `next_offset` with `--offset`.
2. Run `reinacli search "<game-name>" --source vndb --limit 5 --json` to find online candidates. Omit source flags for the configured Mixed sources or use `--sources bgm,vndb` for 2–4 distinct sources in one name search. Inspect both `candidates` and `failed_sources`. A failed source leaves its results unknown.
   Search and preview accept `--language` (zh-CN, zh-TW, en-US, ja-JP) and `--spoiler-level` (0–2) where supported by the provider. They never change saved preferences.
3. Confirm the work and edition before selecting a candidate. Keep its `source` and `external_id` together. Local game IDs identify different records. For Mixed results, decide separately for each selected source.
   - For `bgm` and `vndb`, save the raw search JSON and reuse the selected candidates if complete. For `hikarinagi`, `ymgal`, `kun`, `dlsite`, `erogamescape` or missing fields, fetch the selected detail once with `reinacli metadata get --source <source> --id <external-id> --json`. Repeat any language or spoiler overrides.

### Find missing sources by an existing work ID

```text
reinacli metadata lookup --source bgm --id 3154 --json
reinacli metadata lookup --source vndb --id v2002 --json
```

This read-only command checks Hikarinagi and Kun directly, independently of Mixed preferences. Use a Bangumi subject ID or a VNDB work ID with the v prefix. No title search or recursive expansion is performed. Each successful provider has an array of distinct work IDs under `matches`. An empty array means no visible match. A provider in `failed_sources` could not be checked. Hikarinagi requires login. All providers failing gives a nonzero exit.

Start with the stored IDs from `games get`. Check the edition before choosing, especially when several IDs match or two lookups disagree. Fetch the chosen IDs with `metadata get`. To discover further linked IDs use `--expand` on a single confirmed result. Check `games bindings` for conflicts. Compose only missing records with `metadata compose --update` and apply the patch with `games update` when requested. Never pass the lookup response itself to a write command.

### Fetch confirmed IDs or expand one work

Use one of these read-only requests when details are missing. Do not repeat a successful detail request for composition.

```text
reinacli metadata get --pick bgm:13 --pick vndb:v4 --json > details.json
reinacli metadata get --source kun --id 86 --expand --json > expanded.json
```

- Repeat `--pick SOURCE:ID` once per provider to fetch exactly those IDs in parallel. This skips name searches and automatic expansion.
- Use `--expand` with a single `--source` and `--id` for one hop of linked details from enabled Mixed sources. Failed links leave the primary work intact. This never changes saved preferences.
- Choose either `--pick` or `--source` with `--id` and `--expand`. Both forms return `data.id_type`, `data.sources` and `failed_sources`. Partial success exits with code 0. Check failures and IDs before selecting complete records. A record with `data: null` is only a reference.
- Pass the **entire** response to `metadata compose` so it can use `tag_origins` and `tag_refs` to recalculate tags for your selection. These fields are temporary. Neither response can be submitted directly to games create or update.

### Compose without rewriting provider data

Keep stdout as bytes in a file or pipe. Never retype, summarize, translate or deduplicate provider fields. Use `metadata compose` offline to select exact source IDs and produce ready-to-write JSON. It never calls a provider, starts the app or writes to the library. Replace these sample IDs after checking the edition.

```text
reinacli search "CLANNAD" --sources bgm,vndb --json > hits.json
reinacli metadata compose --file hits.json --pick bgm:13 --pick vndb:v4 --json > create.json
reinacli games create --file create.json --json
```

Before creating, check `games bindings bgm` and `games bindings vndb`. Each pair is [local game ID, external ID string]. If already bound, inspect that record. Stop on conflicting bindings. Recheck before writing after a long lookup. For local installs, add launch fields with a JSON parser or patch the created game separately.

- Each `--file` takes an unmodified search response or metadata get result. Repeat it to combine files. Use `--file -` once for stdin. Select one ID per provider. A detail draft takes precedence over hits for that provider and must match the selected ID. Missing, duplicate or reference-only selections fail.
- Default output has `sources` and `id_type` for creation (one provider or `mixed`). For an existing game use `--update` to emit `upsert_sources` and preserve display mode. Add `--mixed` to select Mixed display with two or more sources. Feed the patch to `games update <game-id> --file patch.json`. A single unmodified `metadata get` draft can also be used directly to switch to that provider.
- After checking the expanded result, select only complete records. For example, if both Kun 86 and VNDB v4 were returned:

```text
reinacli metadata compose --file expanded.json --pick kun:86 --pick vndb:v4 --update --mixed --json > patch.json
```

For refresh, read raw `sources` from `games get`, fetch by stored IDs and compose only successful replacements. Do not remove a missing or failed source. A full record replaces its provider data. Use `remove_sources` only on explicit removal. Verify IDs, title, summary, tags and private provider fields against the saved input, allowing for storage cleanup of empty values. Preserve user overrides. On a mismatch stop and report it.
