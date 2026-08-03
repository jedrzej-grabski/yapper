# yapper

A frog that eats your work notes all day and spits out a Slack summary at the end of it.

```
        .-.       .-.          belly    ▓▓░░░░░░░░  2 yaps
       ( o )     ( o )         sessions 4 today
   .---------------------.     engine   claude CLI · claude-sonnet-5
  /                       \
 |       \_________/       |   waiting for more.
 |                         |
  \                       /
   '---------------------'
     //               \\

┌ swallowed today · Mon 3 Aug ─────────────────────────────────────────────┐
│09:12  started on the parser integration tests                            │
│11:40  standup — punting the migration to next sprint                     │
│                                                                          │
│                                                                          │
│                                                                          │
└──────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────┐
│❯ fixed the timezone bug in the export job                                │
└──────────────────────────────────────────────────────────────────────────┘
 Enter feed it · ^S summarise · ^P prompt · ? help · ^C quit
```

Leave it open in a terminal. Whenever you do something, type a sentence and press
Enter — the frog's tongue snatches it. At the end of the day press `^S`. It reads
your notes *and* the Claude Code sessions you ran that day, and writes a
Slack-formatted summary you can paste or post.

## Install

```sh
brew install jedrzej-grabski/tap/yapper
```

Or from source:

```sh
cargo install --git https://github.com/jedrzej-grabski/yapper
```

First run asks three questions and writes them down. There is nothing else to set up.

## How the summary gets written

Two things go in:

1. **Your notes.** Whatever you typed during the day, with timestamps. This is the
   source of truth for intent, and for anything that happened away from the
   keyboard — meetings, reviews, decisions.
2. **Your Claude Code sessions.** A top-level digest only: each session's title,
   the prompts *you* typed, and the repo and branch you were on. Not tool output,
   not Claude's replies, not file contents.

Then one model call turns both into a Slack message. You can rewrite the
instructions it follows at any time with `^P` — they live in
`~/.config/yapper/system_prompt.md`, and `^R` in the editor restores the default.

### Backends

Pick one at setup, change it later with `yapper config`:

| Backend | Needs | Notes |
| --- | --- | --- |
| `claude-cli` | the Claude Code CLI on your `PATH` | Default. No API key, uses your existing subscription. |
| `anthropic` | an API key | Set `ANTHROPIC_API_KEY`, or store it in the config file. Billed per token. |

## Keys

| Key | Does |
| --- | --- |
| `Enter` | feed the frog |
| `^S` | summarise the day |
| `^P` | edit the system prompt |
| `^Y` | copy the summary |
| `^K` | post it to Slack (asks first) |
| `Tab` | switch between notes and summary |
| `^W` / `^U` | delete a word / the line |
| `?` | help |
| `^C` | quit |

## Without the TUI

```sh
yapper log fixed the export job timezone bug     # append a note
yapper summarize                                # today's summary to stdout
yapper summarize --date 2026-08-02 --copy       # a past day, to the clipboard
yapper harvest                                  # what it found in your transcripts
yapper config --show                            # where everything lives
```

`yapper summarize --post` sends straight to Slack. It cannot be unsent.

## Where things live

Everything is a plain file you can read, grep, edit or delete.

| Path | What |
| --- | --- |
| `~/.config/yapper/config.toml` | backend, model, webhook. `0600`, since it may hold secrets. |
| `~/.config/yapper/system_prompt.md` | the instructions the summariser follows |
| `~/.local/share/yapper/entries/YYYY-MM-DD.jsonl` | your notes, one JSON object per line, append-only |
| `~/.local/share/yapper/summaries/YYYY-MM-DD.md` | generated summaries |

`XDG_CONFIG_HOME` and `XDG_DATA_HOME` are honoured. `YAPPER_CONFIG_DIR` and
`YAPPER_DATA_DIR` override both outright, which is handy for trying it out
without touching your real notes.

## Slack posting

Optional. Create an [incoming webhook](https://api.slack.com/messaging/webhooks),
paste the URL at setup or into `config.toml`, and `^K` will offer to post. yapper
always confirms first, and a webhook is bound to the one channel you created it
for.

If you would rather not wire up a webhook, `^Y` copies and you paste it yourself.

## Notes

- Your transcripts are read from disk and never leave your machine except as part
  of the one summarisation call, to whichever backend you chose.
- Reading a day of transcripts uses an mtime prefilter — a file untouched since
  the day began cannot contain messages from it. On a well-used
  `~/.claude/projects` that is the difference between 277MB and 22MB.
- Nothing is ever deleted. `yapper` only appends.

## Building

```sh
cargo build --release
cargo test
```

Frog frames have a visual check, since a misaligned frame is obvious to a human
and invisible to an assertion:

```sh
cargo test -- --ignored --nocapture eats
```

## Licence

MIT
