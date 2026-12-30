# Learn AI engineering at your current job

Set one goal. `/work` then steers each work day toward AI engineering and teaches you a little each day.
This works on a corporate machine.

## 1. Update

```
cd ~/apps/careerbrew && git pull --ff-only && scripts/install.sh && scripts/install-launcher.sh && scripts/doctor.sh
```

The first time on this machine? Follow [the corporate machine guide](corporate-machine.md) instead, then come back.

The last check can say `ok    warn  claude CLI installed; local auth: needs login`.
Sign in with `claude` if you use Claude Code there. If you use only Codex, that line does not stop `/work`.

Agree the study time with your manager first. Lessons use paid time.

## 2. Set the goal

Type this in your own terminal. An agent cannot set it for you.

```
careerbrew goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30
```

`--minutes` is your lesson time per work day.

Do you have a promotion goal, or a goal of your own kind, with a date? Then the answer starts with `goal added to the queue`. Keep both goals:
on a corporate machine the growth goal still drives your lessons.
`careerbrew goals show` puts the arrow on the goal with the date. Its last line, `lessons follow`, names your growth goal and its minutes.

## 3. Run `/work`

Run `/work` in your agent, as on any day.
An open growth lane starts a lesson unless you explicitly set `daily_lesson` to false.
Run `careerbrew config set daily_lesson true` to turn it back on and opt into the reminder and Today page.
When growth leads, `careerbrew work teacher` asks Orca for one AI lessons terminal each local day.
Outside Orca, run the printed Claude Code command. Each new day starts a fresh chat.
If you run `/work` again before the chat fetches its question, look for the AI lessons tab first. Run the printed command only if the tab is missing.
Once the chat has fetched its question, the next call tells you how to resume it.
For a review card, try to recall the answer before the teacher explains it. For a new topic, the example comes first.
On a work machine, the teacher can ask a public card's engineering question even when it must omit the reference answer because it mentions a job search.
The lesson takes up to 15 minutes by default, limited by the remaining goal budget.
Try "teach me Rust ownership" or "10 minutes". Choose an AI course area, Rust ownership, borrowing or lifetimes, SQL indexes or HTTP caching.
Type `Answer:` and your explanation in that chat. Add `(3 minutes)` at the end to log three minutes of work.
The last marked answer counts, even if you send a short follow-up. The chat passes a topic change to `--change -` on standard input so punctuation stays intact.
Without a duration the answer counts for the day and adds zero minutes. Waiting never earns minutes.
The terminal must mark the turn as human and typed or queued. Headless messages and older records without these markers leave the question open.
The record cannot distinguish a person from a program that types into a terminal.
Finish before local midnight. After that, the old answer cannot be saved.
The plan checks the nearest goal due today or later, then falls back to the first undated goal.
Learning, interview and job-search goals can take priority over AI lessons, as can promotion and custom goals on personal machines.
You still get the growth report, work suggestions and task ranking.
The session returns when the growth goal drives study again.
In manual practice each step is short: a lesson, an exercise, a card or a drill.
You give the answers. The agent never answers for you.
`/work teach` starts an AI lesson only while the growth goal leads and you have study time left.
A lesson ends with one question about the mistake it warns of.
You get one drill a week. After the last AI exercise you get one a day, through all of system design.
A repeat and a new drill take turns. No other subject starts.
Drills that ask about your own past projects stay out: they prepare an interview.

## 4. The three morning lines

| Line | What it means |
|---|---|
| Your share against the target | The part of your finished work hours, last 28 days, that was AI engineering. The target starts 10 points above the share you had when you set the goal, and grows 10 points each month, up to 50%. With fewer than 5 finished tasks at that time, it starts at 10%. |
| Top AI task | The open task of yours that builds the skill most, in careerbrew's order. |
| Today's idea | One piece of real work you could take on. |

`careerbrew work growth` shows the same numbers at any time.
`careerbrew config set growth_share_max 30` sets a lower ceiling (10 to 100).

## 5. Accept an idea

An idea waits in your inbox as a proposed task. Nothing is planned until you accept it.

```
careerbrew day inbox
careerbrew day accept <id>
careerbrew day dismiss <id>
```

careerbrew adds at most one idea a day, and none while 3 wait.

A line that ends in `goal  (accept or dismiss)` is not an idea.
careerbrew wrote it while you had no goal: it suggests a goal for your biggest promotion gap.
Dismiss it if you do not want that goal. To accept it, use Notifications in the web app. Your growth goal still drives your lessons.

## 6. Change or stop

- **Change the time:** run the `goals set` command again with a new `--minutes`.
- **Stop:** run `careerbrew goals remove "Grow into AI engineering"` in your own terminal, or remove it in the web app, under Goals. The next `/work` has no lane and no AI ranking.
- **Skip a day:** say so. An open step waits.

## 7. Where the data lives

All of it is in `private/` in your careerbrew folder, encrypted: the goal, your answers, your progress and a daily count of AI hours.
[Privacy](privacy.md) lists each file.

## 8. What never leaves the machine

- careerbrew sends none of your goal, answers, progress or task titles anywhere.
- It never copies work data to your personal machine.
- What you type in the chat goes to your agent's AI provider, like any other chat. Use made-up examples: no company code or data in an answer.
