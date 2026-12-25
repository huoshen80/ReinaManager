## Library backups and recovery

`reinacli database backup --json` creates a 7z archive of the database and custom covers and returns its path. Report it to the user. Game saves are separate. `reinacli savedata $game --json` only lists save backup counts and records.

1. Restore only when the user requested replacing this library with a specific file. Confirm the environment and file. A 7z backup replaces both database and custom covers. A db file replaces only the database.
2. Check `reinacli app status --json`. Restore needs an idle headless host. A hidden GUI still counts. If authorized, close it with `reinacli app quit` and recheck status. If closed, the restore command can start the host itself. Wait for running games and installations to finish.
3. Example for an authorized restore: `reinacli database restore "D:\Backups\reina.7z" --confirm --json`. Stop if the protective backup fails. A successful restore exits the host. Reopen with `games list` and verify expected records.
4. On failure preserve and report recovery paths. Do not retry blindly. For `manual_recovery_required`, only `app status` and `app quit` remain available. Record the old database, old custom covers and protective backup locations before quitting. The warning disappears at exit. After authorized shutdown the user must recover manually before any restart or command that could start the host.
