## Playtime and sessions

Convert the user's local date and time to Unix seconds using their time zone before recording. Read the session back and convert to the same zone for verification. A manually recorded session's `date` is its local end date. A session starting Sunday at 23:50 and lasting 42 minutes ends on Monday, but all 42 minutes count toward Sunday's 23:00 distribution bucket.

Use `reinacli stats summary --json` for library totals and `reinacli stats game $game --json` for one game. For a timeline, use `reinacli stats recent --json` or `reinacli stats sessions $game --limit 20 --offset 0 --json`. Both session lists accept 1–100 rows per page. Increase the offset to inspect older sessions.

```text
reinacli stats distribution --start-date 2026-01-01 --end-date 2026-01-31 --game-id $game --game-id $otherGame --json
```

Both local dates are inclusive. Omit all `--game-id` options for the whole library. Minutes are grouped by the local hour and weekday of the session start, Sunday first. Do not interpret these buckets as minutes split across clock hours. Live counters in `games running` are seconds.

For a requested correction, check existing sessions for duplicates first. `reinacli stats add-session $game --start-time 1735732800 --duration 42` adds 42 minutes with a Unix start time in seconds. For removal, verify the session's game, timestamp and duration. `reinacli stats delete-session $session` takes a **session ID**. Re-read the sessions and totals after either change.
