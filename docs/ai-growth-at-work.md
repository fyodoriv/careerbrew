# Learn AI engineering at your current job

Set one goal. `/work` then steers each work day toward AI engineering and teaches you a little each day.
This works on a corporate machine.

## 1. Update

```
cd ~/apps/careerbrew && git pull --ff-only && scripts/install.sh && scripts/doctor.sh
```

The last check can say `FAIL claude CLI installed; local auth: needs login`.
Sign in with `claude` if you use Claude Code there. If you use only Codex, that line does not stop `/work`.

Agree the study time with your manager first. Lessons use paid time.

## 2. Set the goal

Type this in your own terminal. An agent cannot set it for you.

```
careerbrew goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30
```

`--minutes` is your lesson time per work day.

Do you have another goal with a date? Then the answer starts with `goal added to the queue`. Keep both goals:
on a corporate machine the growth goal drives your lessons from any place in the queue.
`careerbrew goals show` still puts the arrow on the other goal. `careerbrew work growth` shows that the growth goal works.

## 3. Run `/work`

Run `/work` in your agent, as on any day.
It opens one session named `AI lessons` and keeps it all day.
Each step is short: a lesson, an exercise, a card or a drill.
You give the answers. The agent never answers for you.
`/work teach` starts the lesson at any time.
You get one drill a week. After the last AI exercise you get one a day, through all of system design.
A repeat and a new drill take turns. No other subject starts.

## 4. The three morning lines

| Line | What it means |
|---|---|
| Your share against the target | The part of your finished work hours, last 28 days, that was AI engineering. The target starts at 10% and grows 10 points each month, up to 50%. |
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

## 6. Change or stop

- **Change the time:** run the `goals set` command again with a new `--minutes`.
- **Stop:** remove the goal in the web app, under Goals. The next `/work` has no lane and no AI ranking.
- **Skip a day:** say so. An open step waits.

## 7. Where the data lives

All of it is in `private/` in your careerbrew folder, encrypted: the goal, your answers, your progress and a daily count of AI hours.
[Privacy](privacy.md) lists each file.

## 8. What never leaves the machine

- careerbrew sends none of your goal, answers, progress or task titles anywhere.
- It never copies work data to your personal machine.
- What you type in the chat goes to your agent's AI provider, like any other chat. Use made-up examples: no company code or data in an answer.
