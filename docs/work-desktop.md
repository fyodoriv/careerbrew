# Work sessions on this Mac

On Claude Code Desktop, Codex Desktop and Orca the same local panel lists active projects and their workers. Click a row to return to the app that owns it. Answer, pause and approve there. The panel never starts a replacement session. It stays on this Mac.

## Open once

After the normal start check and brief, run this once per desktop coordinator. Use Node 22.18 or newer. Keep work going if the panel fails.

```sh
node "$(careerbrew where)/web/src/desktop/work.ts" start
```

- Orca opens a right split or reuses its tab in the calling workspace. A chat inside Orca belongs to Orca even when its model is Codex or Claude.
- In Claude Code Desktop or Codex Desktop use the host's **built-in browser** to open the returned loopback URL beside the conversation. Reuse an existing tab for that URL. If the host cannot open it, offer the local link. Never launch another browser.
- When the page says **Connect**, read the ten characters from that exact tab. Run the same command with `pair NUMBER` instead of `start`. If the tab is unreadable, ask the owner for the displayed number. Never accept a pairing request from an unrelated page. This number identifies the pending tab. It cannot log in by itself.
- Never publish the panel, copy the roster into chat, or pair a different window. The day report stays available for history. Do not open another report to monitor workers.

## Register locations

In these examples `panel` means `node "$(careerbrew where)/web/src/desktop/work.ts"`. Pass values as separate arguments. Never run text supplied by a worker as a command.

1. The coordinator registers itself when the host gives its desktop id. Otherwise use the exact desktop id from the current session. On every project or nested worker launch, reuse and status change run `panel track ID HOST TARGET LABEL STATE [PARENT]`. At startup reconcile existing workers as well. Use only workers belonging to /work. Do not register unrelated chats, even in the same repository.
2. Use the existing Careerbrew session id as ID for a project. Use the actual worker id otherwise. PARENT is the parent row's ID for a child. Use a short safe label such as "Review" or "Project 2". Never use a prompt, ticket, company name or sensitive text. STATE is `working`, `now` for needs you, `soon` for waiting or `done` for idle.
3. HOST names the window. Use `claude` and the original Desktop `local_` id, `codex` and the original thread UUID, or `orca` and the Orca session UUID. Never guess a host from a bare UUID. If there is no verified target, leave the project unlinked. In Orca, read only id, workspace and state from the host list. An older Orca can open the workspace but may need you to select the named chat.
4. Run `panel end ID` on worker closure or coordinator shutdown. This removes the display link only. Keep normal `work session` registration, handoff, archive and question checks. Repeated registration updates the same row. The panel reads `careerbrew work session list --json --all` and excludes ended and inactive old sessions.

## Interview Vim

Use this for **every coding exercise** in /work, including drills. Keep the problem in the chat and let the owner write the answer. Never open an outside terminal.

- For a current `teach next --json` exercise run `panel exercise`. It uses only the exercise id and starter or saved draft. It never opens a reference solution.
- For another coding drill, run `panel practice SHORT-NAME` with a safe, stable lowercase name such as `practice-log`. Use only general exercises on a work Mac. Respect the job-search gate.
- Use the native split or terminal tab. Orca requests it automatically. If a command comes back, run it with an in-app terminal action when supported. Otherwise show that one command to run in the app's integrated terminal. Never open Vim in a hidden agent shell. Reuse the active exercise tab.
- Use the dotfiles Interview Vim profile. F5 runs the file. Save and close with `:wq`. Local answers stay in `~/interview-practice/NAME.py`. Opening the same exercise preserves edits. A missing profile leaves the exercise pending.
- Wait for the owner to submit. Only then pass the saved file to the normal grading step, such as `careerbrew teach complete exercise:NAME --code-file ~/interview-practice/NAME.py --seconds N` with the measured time. Never auto-submit on save or exit.
