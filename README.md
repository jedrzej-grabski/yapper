# yapper

A frog that eats your work notes all day and spits out a Slack summary at the end of it.

```
        .-.       .-.                      belly    ▓▓░░░░░░░░  2 yaps
       ( o )     ( o )                     sessions 4 today
   .---------------------.                 engine   claude CLI
  /          . .          \                model    claude-sonnet-5
 |       \_________/       |
 |                         |               waiting for more.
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
your notes *and* the Claude sessions you ran that day — Claude Code and Claude
Desktop alike — and writes a Slack-formatted summary you can paste or post.

## Install

```sh
brew install jedrzej-grabski/tap/yapper
```

Or from source:

```sh
cargo install --git https://github.com/jedrzej-grabski/yapper
```

First run asks four questions and writes them down. There is nothing else to set up.

## How the summary gets written

Two things go in:

1. **Your notes.** Whatever you typed during the day, with timestamps. This is the
   source of truth for intent, and for anything that happened away from the
   keyboard — meetings, reviews, decisions.
2. **Your Claude sessions.** A top-level digest only: each session's title, the
   prompts *you* typed, and the repo and branch you were on. Not tool output, not
   Claude's replies, not file contents. Both places Claude keeps sessions on disk
   are read:
   - **Claude Code** — one transcript per session, under `~/.claude/projects`.
   - **Claude Desktop**, agent mode only — under
     `Library/Application Support/Claude`. Ordinary desktop chats live on the
     server with nothing on disk, so those cannot be read at all.

   The two go into the brief under separate headings, since a desktop session
   usually has no repo attached and should not be read as work on one.

Then one model call turns both into a structured brief — fixed sections, terse
bullets, ticket refs and branches carried through verbatim:

```
*Daily Brief · Monday 3 Aug*

*Shipped*
• Consultant login redirect — fixed, merged to `main`

*In progress*
• `PRD1-6847` cross-tenant credential theft — confirmed valid, scoping fixes

*Decisions*
• Supplier migration punted to next sprint (standup)

*Blocked*
• m2m fix — waiting on staging creds
```

Empty sections are dropped, so most days use three or four. You can rewrite the
instructions it follows at any time with `^P` — they live in
`~/.config/yapper/system_prompt.md`, and `^R` in the editor restores the default.

### Scoping it to work repos

By default yapper summarises everything you touched. Set `only_repos` to keep side
projects out of a work brief:

```toml
only_repos = ["Delve"]              # every repo under a Delve/ directory
only_repos = ["Delve/platform"]     # just that subtree
only_repos = ["Delve", "infra"]     # either
```

Patterns match on whole path components, so `Delve` matches
`~/Repositories/Delve/platform` and its worktrees but never `~/src/Delvers`. A
pattern containing a slash has to match consecutively. Check what a filter lets
through with `yapper harvest`, and what it excludes with `yapper harvest --all`.

The filter is about repositories, so it only has a say where there is one. A
Claude Desktop session that attached a folder is filtered on it like any other; a
session with no folder — which is most of them — is kept whatever the filter says,
because otherwise setting `only_repos` would silently drop every desktop session.
Run `yapper harvest` before your first summary if that matters to you.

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
| `^X` | throw it all up — clears today's yaps (asks first) |
| `Tab` | switch between notes and summary |
| `^W` / `^U` | delete a word / the line |
| `?` | help |
| `^C` | quit |

## Without the TUI

```sh
yapper log fixed the export job timezone bug     # append a note
yapper summarize                                # today's summary to stdout
yapper summarize --date 2026-08-02 --copy       # a past day, to the clipboard
yapper harvest                                  # what it found in your sessions
yapper harvest --all                            # ignore the repo filter
yapper config --show                            # where everything lives
```

`yapper summarize --post` sends straight to Slack. It cannot be unsent.

## When a day ends

At 5 am, not midnight. A yap logged at 00:12 belongs to the evening it came
from: it stays in that day's feed, `yapper summarize` includes it, and the next
day's session starts clean. A TUI session also keeps the day it opened on, so
working past midnight never splits your notes in two.

## Where things live

Everything is a plain file you can read, grep, edit or delete.

| Path | What |
| --- | --- |
| `~/.config/yapper/config.toml` | backend, model, repo filter, webhook. `0600`, since it may hold secrets. |
| `~/.claude/projects` | read-only: Claude Code transcripts. `claude_projects_dir` overrides it. |
| `~/Library/Application Support/Claude/local-agent-mode-sessions` | read-only: Claude Desktop agent-mode sessions. `claude_desktop_dir` overrides it. |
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
- Claude Desktop sessions come with an audit log of every turn, which is what lets
  a session running across several days contribute only that day's prompts. When
  there is no audit log, or it is too old to say which turns were typed, the
  session falls back to its opening message.
- Nothing is ever deleted. `yapper` only appends.

## Building

```sh
cargo build --release
cargo test
```

The frog's frames have visual checks, since a misaligned frame is obvious to a
human and invisible to an assertion. Each prints real frames to read:

```sh
cargo test -- --ignored --nocapture idles      # the full passive idle cycle
cargo test -- --ignored --nocapture eats       # the tongue snatch
cargo test -- --ignored --nocapture digests
cargo test -- --ignored --nocapture spits
```

## Releasing

`.github/workflows/release.yml` runs on every merge into `main`. It only acts when
the version in `Cargo.toml` has changed, so ordinary merges are a no-op:

1. `cargo test` and `cargo clippy -D warnings` on macOS — a tag never ships
   without the suite having seen it.
2. If `v<version>` is not already tagged: tag it and cut a GitHub release.
3. Rewrite `tag:` in the tap formula and push, so `brew upgrade yapper` picks it up.

So cutting a release is one line in a PR:

```toml
version = "0.3.0"
```

The cross-repo push needs a token, since `GITHUB_TOKEN` is scoped to this repo
only. Create a fine-grained PAT with **Contents: read and write** on
`jedrzej-grabski/homebrew-tap`, then:

```sh
gh secret set TAP_TOKEN --repo jedrzej-grabski/yapper
```

Without it the tag and release still happen and the tap step fails loudly, rather
than leaving you thinking a release shipped when brew never saw it.

## Licence

MIT
