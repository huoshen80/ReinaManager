## App and game processes

`reinacli app status --json` checks the current instance without starting it. `reinacli ping --json` tests connectivity and can start a headless host. A hidden tray window still has `gui: true`. Opening ReinaManager normally can activate the GUI on an existing headless instance.

- Check `reinacli games running --json` before launching. It lists only sessions monitored by this instance. Verify the local ID and launch settings with `games get`.
- On request, run `reinacli games launch $game` for active-time tracking or add `--elapsed` for elapsed time. Check the running list again. Headless mode does not run the GUI's automatic save backup on game exit.
- `reinacli games stop $game` can terminate a process and lose unsaved progress. Use only when requested. Wait for settlement, check `games running` and verify the session with `stats sessions`. On Windows the process may outlive monitoring. On Linux avoid changing the Steam binding while running.
- `reinacli app quit` exits the whole app, including its GUI. Only quit when authorized. The app refuses while a game or installation is busy. Never stop a game just to force a restore. Recheck with `app status`, which also works when the app is closed.
