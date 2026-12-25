## Collections

Only real groups and categories are managed here. Developer views are derived. Root groups contain categories and only categories hold games. Use returned IDs, never list positions. Replace each placeholder with a UUIDv7 from query results.

1. Inspect `reinacli collections list --json`. If needed, create a root with `reinacli collections create "Library" --json`. Use its ID in `reinacli collections list --parent-id $group --json`. Optional `--sort created_at`, `updated_at` or `game_count` with `--order desc` changes only the query order.
2. Reuse an existing category or run `reinacli collections create "Backlog" --parent-id $group --json`. Confirm it with `reinacli collections get $category --json`.
3. Find local IDs via `games list`. Inspect `reinacli collections games $category --json` and `reinacli games collections $game --json` for the two directions of membership.
4. Prefer incremental edits. `reinacli collections add $category $game $otherGame` adds games to the category. `reinacli collections remove $category $game` removes membership only. Check the resulting IDs.

### Edit the hierarchy

- Rename with `reinacli collections rename $category "Next up"`. Move a category to another root with `reinacli collections move $category --parent-id $otherGroup`. Check its parent and members afterwards. The category ID, games and manual order stay intact. A group cannot become a category and nested categories are invalid.
- `reinacli collections update $category --file patch.json` accepts a nonempty patch such as `{"name":"Next up","parent_id":"01900000-0000-7000-8000-000000000012","icon":null}`. Use a nonblank name up to 200 characters, a root UUIDv7 and a string icon or null to clear it. Omit unchanged fields. Group and category `sort_order` cannot be edited.
- Before `reinacli collections delete $category`, check the ID and all affected children. Deleting a root also removes its categories and membership links. Game records remain.

### Replace or reorder only on request

Separate selection from ordering. For "take the first two by creation time, then store them descending", select two IDs from the ascending query first. Reverse only those two. Verify the exact ordered IDs against that selection after moving or renaming the category.

Read the full current set again immediately before writing. Stop if it changed unexpectedly. Add or remove at most 100 games per call. Replacing a game's categories accepts up to 100 category IDs. Replacing a category's games accepts up to 10,000 IDs. Never split a replacement across calls.

- `reinacli collections set-games $category $game $otherGame` replaces all games in that category.
- `reinacli games set-collections $game $category $otherCategory` replaces all categories for that game.
- Omitting the list after the target ID in either replacement clears all of its memberships.
- `reinacli collections reorder $category $otherGame $game` changes only the order. Include every current game ID exactly once. Verify with `reinacli games list --collection $category --sort manual --all --json`.
