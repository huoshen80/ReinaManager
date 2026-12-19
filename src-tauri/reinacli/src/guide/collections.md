## Collections

Only real groups and categories are managed here. Developer views are derived. Root groups contain categories and only categories hold games. Use returned IDs, never list positions. The numbers below are examples.

1. Inspect `reinacli collections list --json`. If needed, create a root with `reinacli collections create "Library" --json`. Use its ID in `reinacli collections list --parent-id 8 --json`. Optional `--sort created_at`, `updated_at` or `game_count` with `--order desc` changes only the query order.
2. Reuse an existing category or run `reinacli collections create "Backlog" --parent-id 8 --json`. Confirm it with `reinacli collections get 9 --json`.
3. Find local IDs via `games list`. Inspect `reinacli collections games 9 --json` and `reinacli games collections 123 --json` for the two directions of membership.
4. Prefer incremental edits. `reinacli collections add 9 123 456` adds games to the category. `reinacli collections remove 9 123` removes membership only. Check the resulting IDs.

### Edit the hierarchy

- Rename with `reinacli collections rename 9 "Next up"`. Move a category to another root with `reinacli collections move 9 --parent-id 12`. Check its parent and members afterwards. The category ID, games and manual order stay intact. A group cannot become a category and nested categories are invalid.
- `reinacli collections update 9 --file patch.json` accepts a nonempty patch such as `{"name":"Next up","parent_id":12,"icon":null}`. Use a nonblank name up to 200 characters, a positive root ID and a string icon or null to clear it. Omit unchanged fields. Group and category `sort_order` cannot be edited.
- Before `reinacli collections delete 9`, check the ID and all affected children. Deleting a root also removes its categories and membership links. Game records remain.

### Replace or reorder only on request

Separate selection from ordering. For "take the first two by ascending ID, then store them descending", select two IDs from the ascending query first. Reverse only those two. Verify the exact ordered IDs against that selection after moving or renaming the category.

Read the full current set again immediately before writing. Stop if it changed unexpectedly. Add or remove at most 100 games per call. Replacing a game's categories accepts up to 100 category IDs. Replacing a category's games accepts up to 10,000 IDs. Never split a replacement across calls.

- `reinacli collections set-games 9 123 456` replaces all games in category 9.
- `reinacli games set-collections 123 9 10` replaces all categories for game 123.
- Omitting the list after the target ID in either replacement clears all of its memberships.
- `reinacli collections reorder 9 456 123` changes only the order. Include every current game ID exactly once. Verify with `reinacli games list --collection 9 --sort manual --all --json`.
