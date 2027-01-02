# Work panel on this Mac

Claude Code Desktop, Codex Desktop and Orca show the same careerbrew web app with Today, Jobs and Practice. Today lists active projects and their workers. Click a row to return to the app that owns it. Answer, pause and approve there. The panel never starts a replacement session. It stays on this Mac.

## Open once

After the normal start check and brief, run this once per desktop coordinator. Use Node 22.18 or newer. Keep work going if the panel fails.

```sh
node "$(careerbrew where)/web/src/desktop/work.ts" start
```

- The command starts or reuses the signed web server. It opens no browser. If it says to update careerbrew, update the installed checkout first.
- Orca opens a right split or reuses this window's panel tab in the calling workspace, even after you changed views. It never takes another tab of the app, such as an exercise or a report. A chat inside Orca belongs to Orca even when its model is Codex or Claude.
- In Claude Code Desktop or Codex Desktop use the host's **built-in browser** to open the returned loopback URL beside the conversation. If a pane already shows the panel, reuse it. Then do not repeat the link in chat or send it as a new prompt: Claude can open a second tab for it. If the host cannot open it, offer the local link once. Never launch another browser.
- Use only the app you are in. Never start another desktop app or Chrome for the panel. A click on a worker row is the one action that switches apps.
- The `panel=` value in the link's query names the window. Every view keeps it, so the tab is found again, also after the daemon restarts. It grants no access.

In Today, open **Daily update** to edit, copy or send the current draft. **Open daily update** in Dashboard takes you to the same section. **Copy update** stays beside the draft and waits for the current day log.

## First sign-in

A browser that is already signed in opens the app at once. A signed-out one shows a ten-character code in the same tab, also after the sign-in expires or is rotated. The panel has no button that opens another browser. The owner runs this in the app's terminal and types the code:

```sh
node "$(careerbrew where)/web/src/desktop/work.ts" approve
```

- **Only the owner approves. An agent never runs `approve`**, never types a code and never reads a code from a tab.
- Type only the code in your own panel. It works once, for that tab and the server that showed it, and expires after two minutes. The panel then shows the next code by itself. Approval checks pause while the tab is hidden. Return to the panel within two minutes of approval to finish signing in. If it shows a new code, the earlier approval expired.
- A failed request is retried after 1.5, 3 and 6 seconds. Then the panel stops and waits for **Check again**, which also picks up a sign-in made in another tab.
- **Approval signs the browser in to careerbrew, not only that tab**, the same as `careerbrew open`. New tabs and restarts stay signed in until the sign-in expires or `careerbrew web rotate-token` runs. Never publish the panel or pair a different window.
- The check for an interactive terminal stops accidents. It does not stop a hostile program that already runs as you.

## How it connects

The web server relays `/api/desktop/sessions`, `/focus` and `/vim` to a small local daemon. These need the normal token. `/api/desktop/pair` gives a token only after the approval above. The daemon listens on a Unix socket in `~/.local/state/careerbrew/desktop` that only the owner can open. It has no network port and receives no command, path or host id from the browser. On a work computer, Interview Vim from the panel opens general practice only. The daemon asks Orca for sessions only after an Orca window or worker registered.

If the panel goes offline or refuses sign-in, run `/work` in the same chat and retry in the existing panel. A new sign-in link takes precedence over a pending approval. The panel saves the browser cookie and proof through the normal session route after it accepts an approval.

### One daemon per data folder

Each data folder has its own socket and daemon, so two `CAREERBREW_HOME` values under one account never share workers, lessons or sign-in codes. The socket name is a hash of the folder's real path: a link or a relative path to the same folder reaches the same daemon. The web server and the daemon name that folder in every request and refuse any other. If the socket path is too long for macOS, both use `/tmp/careerbrew-desktop-<user id>`, private to the owner. Run `start`, `track`, `end` and `approve` with the same `CAREERBREW_HOME` as the window.

### Updates

The released work panel uses a separate address and one bridge for the whole home folder. Its private socket supplies the panel address. Worker links and their hierarchy live only in that bridge's memory, and its browser list provides only temporary row keys and display labels. While the bridge is reachable, `/work` keeps it and skips starting the signed panel. This applies to every data folder under this account. In Orca, it brings the existing tab forward if it finds it in the calling workspace. Otherwise open the printed address once.

The old socket does not name its data folder. So `track` and `end` send nothing by default, and the old list stays frozen. If you opened that panel for this data folder, run `panel released` once in a terminal and type `yes`. Then `track`, `end` and the Claude or Codex coordinator registration go to the old panel, from this data folder only. `start` does not add an Orca chat to the old list, so it cannot store a second entry for one chat; run `track` for a new one that is missing. `end` for an Orca chat removes it with and without the `orca_session_id:` prefix. The answer ends with that bridge. If the bridge is replaced while you answer, nothing is saved: run the command again. Another data folder is refused. If you are not sure, do not answer yes.

For a sign-in code on the old panel, run `panel approve` as usual.

When the active work finishes, close the old panel and wait for the bridge to exit after 12 hours of inactivity. Its idle check runs once a minute. Another `/work` start or worker change while it is still running restarts the idle clock. Then run `/work` to open the signed panel. It can still list sessions saved in the selected data folder. Register any workers whose links existed only in the old bridge again.

### Updates to the signed panel

An open panel keeps its daemon running, so each `start` checks the daemon's Node code. If that code differs, the start replaces the daemon for this data folder. The launch lock allows one replacement at a time. If the initial check takes longer than two seconds, startup tries that read once more. It never repeats a write after a timeout.

1. The old daemon hands over its worker links and windows on the private socket. It then removes its own socket, refuses further requests and exits. No process is signalled.
2. The new daemon checks for shared IDs before replaying links from older versions. It checks every link and window again. A rejected one is dropped with a message: register that worker again.
3. Sign-in codes, pending approvals and row keys are not handed over. A tab that waits for approval shows a new code.

The first Orca exercise after a background update also checks whether an existing panel supports the shared terminal lock. For a panel that predates the lock, the adapter uses `lsof` on that one private socket to identify its process before handover. An older panel can finish a request it already accepted. The new adapter waits up to two seconds for it to exit before opening a terminal. New requests also reserve the previous lock path with a link to a private folder. The last request removes the link. After a crash the next request can recognize that link even if the folder is empty. This keeps an older command that was waiting from starting a second editor. The older command left no owner marker, so its lock alone cannot prove that it has stopped, even after 90 seconds. If the process is still busy, cannot be identified or holds the previous lock, check for an existing Interview Vim terminal first. The command stays available in the same app. A drill without a running panel starts no service.

The `track` and `end` commands wait up to nine seconds for this data folder’s replacement lock. Retry a command that times out. The replacement has eight seconds to start. If it does not start, the links are gone: register the workers again. If a daemon cannot hand over, it keeps running and `start` says how to recover. Drafts are files, so no update changes them.

## Register locations

In these examples `panel` means `node "$(careerbrew where)/web/src/desktop/work.ts"`. Pass values as separate arguments. Never run text supplied by a worker as a command.

1. The coordinator registers itself when the host gives its desktop id. Otherwise use the exact desktop id from the current session. On every project or nested worker launch, reuse and status change run `panel track ID HOST TARGET LABEL STATE [PARENT]`. At startup reconcile existing workers as well. Use only workers belonging to /work. Do not register unrelated chats, even in the same repository.
2. Use the existing Careerbrew session id as ID for a project. Use the actual worker id otherwise. PARENT is the parent row's ID for a child. Use a short safe label such as "Review" or "Project 2". Never use a prompt, ticket, company name or sensitive text. STATE is `working`, `now` for needs you, `soon` for waiting or `done` for idle.
3. HOST names the window. Use `claude` and the original Desktop `local_` id, `codex` and the original thread UUID, or `orca` and the Orca session UUID. Never guess a host from a bare UUID. If there is no verified target, leave the project unlinked. In Orca, read only id, workspace and state from the host list. An older Orca can open the workspace but may need you to select the named chat. macOS can deliver a link without changing the selected chat. If Claude or Codex stays on its start screen, use its session list to select the existing chat. Never resume a copy to display it.
4. Run `panel end ID` on worker closure or coordinator shutdown. This removes the display link only. Keep normal `work session` registration, handoff, archive and question checks. Repeated registration updates the same row. The panel reads `careerbrew work session list --json --all` and excludes ended and inactive old sessions.

For an Orca chat registered with its own session ID, the panel accepts that ID with or without the `orca_session_id:` prefix. Either form updates or ends the same registration and finds the same parent. A child can arrive first. It stays with the first matching registered parent across updates and restarts. A status update can repeat the original parent ID. To move a child to another app that now uses that same ID, first run `panel track` for the child without PARENT to detach it. Then register it with the new parent. For an unrelated ID, one update is enough. A new status replaces the previous one. The link still identifies the project if the Orca list is unavailable. The desktop daemon keeps these links for one data folder. Separate project IDs and links to other apps still use their exact IDs.
If another registration uses the bare ID, use the prefixed Orca ID for a parent or an end command. The two links stay separate until the Orca link ends, even across a daemon handover. If another app takes the bare ID after an Orca update, the service moves the Orca status, parent and attached children together to the prefixed ID. If both IDs are taken, give the new worker a separate ID. Closing the other app leaves its children at the top level. Retrying that close cannot remove the Orca chat.

## Interview Vim

Use this for **every coding exercise** in /work, including drills. Keep the problem in the chat and let the owner write the answer. Never open an outside terminal.

- In Orca, Practice and the chat command look for the same terminal when the workspace, data folder and exercise match. If both start together, the second request selects the terminal created by the first. Both keep the saved draft. Another workspace or draft can open without waiting.
- The launch lock covers draft creation and the terminal lookup and request. It ends when the request returns or fails. After an interruption, the next request can recover a marked lock at least 90 seconds old once the process that held it has exited.
- The Practice button opens the current coding exercise on a personal machine. If the current step is something else, it opens a reusable scratch file called `practice.py`. An unavailable teacher still reports an error.
- After loading a new step, wait for the machine check to finish. The grading instruction names the new exercise. Check that name before submitting.
- For a current `teach next --json` exercise run `panel exercise`. It uses only the exercise id and starter or saved draft. It never opens a reference solution. The button on Teach me also sends the exercise on screen. If the lesson moved on, nothing opens: press **Load the current step**.
- For another coding drill, run `panel practice SHORT-NAME` with a safe, stable lowercase name such as `practice-log`. Use only general exercises on a work Mac. Respect the job-search gate.
- Use the native split or terminal tab. Orca requests it automatically. If a command comes back, run it with an in-app terminal action when supported. Otherwise show that one command to run in the app's integrated terminal. Never open Vim in a hidden agent shell. Reuse the active exercise tab.
- Use the dotfiles Interview Vim profile. F5 runs the file. Save and close with `:wq`. Local answers stay in `~/interview-practice/NAME.py` for the checkout's own `private` data folder. Each other data folder has its own subfolder and terminal title, both named by a short hash of the folder's real path. Opening the same exercise preserves edits. This includes a previous passing answer. For a fresh attempt, save that answer under another name before you start. An older file outside a data folder’s own subfolder stays in place. The panel never imports it across folders. A missing profile leaves the exercise pending.
- Wait for the owner to submit. Only then run `panel grade NAME SECONDS` with the measured time, and the same `CAREERBREW_HOME` as the window. It passes that data folder's draft to `careerbrew teach complete`. Do not build the file path yourself. Never auto-submit on save or exit.
