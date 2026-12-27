# Crash reports and usage counts

How VNCove's opt-in reports work, for contributors. [Privacy](../PRIVACY.md#crash-reports-and-usage-counts) says the same for readers. If one changes, change both, and the text behind **What's sent?** in `src/components/WhatIsSent.tsx`.

There are three separate things:

| | Goes to | Default |
|---|---|---|
| Report a problem | A GitHub issue the reader sees, edits and posts | Only when chosen |
| Crash reports | PostHog, EU servers | Off |
| Usage counts | PostHog, EU servers | Off |

VNCove has its own small sender and no PostHog library, because a library collects more than we want.

## What a message holds

`src-tauri/src/telemetry/message.rs` lists every event, field and word that can be sent. Everything is a fixed word, a number or a place in VNCove's own code. `allowed()` checks each message when it is queued and again when it is sent, and drops one that has anything else. Places and function names in a crash are checked by their form, not against a list.

| Event | Switch | Fields besides the common ones |
|---|---|---|
| `app_opened` | Usage | `result`: how VNCove closed the time before |
| `import_finished`, `game_launched`, `sandbox_started`, `backup_finished`, `restore_finished`, `game_update_finished` | Usage | `engine`, `result`, and `code` if it failed |
| `sandbox_turned_off` | Usage | `engine` |
| `feature_opened` | Usage | `feature`, once per run |
| `crash` | Crash | `error`, `place`, `trace` |
| `deletion_requested` | Neither | None. It has only the install number and `channel` |

The common fields are `app_version`, `system`, `system_version`, `processor`, `channel`, and `$geoip_disable`, which tells PostHog not to look up a place. Times in a message are rounded to the hour. The request around it has the exact time of sending, and PostHog stores that and the time of arrival.

Never add a title, developer, VNDB ID, file or folder name, path, user or computer name, error text, or anything typed by the reader or read from a game. Many visual novels are private or adult, and an unusual name alone can identify someone.

### Adding an event or a word

1. Add it to `message.rs`. For an error, add a rule to `code.rs`, which turns the error's text into a code. The text itself stays on the computer.
2. Mirror it in `scripts/telemetry/queries.mjs`. A test fails if the two lists differ.
3. If it is a new kind of information, change the three texts named above, and ask before merging. People agreed to the old list.
4. Run `cargo test --lib telemetry`. `nothing_private_is_ever_queued_or_sent` fills a library with made-up private names, makes everything fail, and looks for those names in all that was queued or sent.

## On the reader's computer

Everything is in `reports/` in VNCove's data folder:

- `reports.json`: the switches, install number, waiting messages and the last 50 sent. It is removed when both switches are off, unless a deletion request still has to be sent.
- `running.json` and `crashes.jsonl`: show that VNCove is running and where it crashed. They exist with the switches off too, so that VNCove can offer a report at the next start. A normal close empties them.

At most 50 messages wait, for at most 7 days. Sending happens on its own thread, and neither starting nor closing VNCove waits for it. The first message of a run waits five seconds, so that starting VNCove comes first. Without a connection VNCove tries again later, up to about half an hour apart, and says nothing. PostHog can ask for a longer wait, but not for more than half an hour. **Delete my data** ends any such wait. If another message is being sent at that moment, the request follows it, within about 20 seconds. If VNCove closes first, it goes out at the next start.

A hard kill or a crash inside a system library leaves no details. VNCove notices it at the next start and reports `unexpected_close`. A restart of the computer in between doesn't count.

## Which builds send

| Build | Sends to |
|---|---|
| Built with `VNCOVE_TELEMETRY=live`, as the release workflow does | The project, `channel` = `live` |
| Built with `VNCOVE_TELEMETRY=test` | The project, `channel` = `test`, which the dashboards leave out |
| Any other, including every development build and fork | Nowhere |

A debug build is never `live`. To see what a build that isn't live would send:

```sh
scripts/telemetry/stand-in.mjs 8123
VNCOVE_TELEMETRY_MOCK=http://127.0.0.1:8123 npm run tauri dev
```

Forks: `PROJECT` in `sender.rs` is VNCove's project. Use your own, or leave the build setting out.

## Reading a crash

A report has the kind of error, the place and up to eight of VNCove's own functions.

- `src/saves/mod.rs:120` is a line in that version's Rust code: check out its tag.
- `assets/index-abc.js:34:1153` is a place in the built interface. Check out the tag, run `npm ci`, then `scripts/telemetry/locate.mjs assets/index-abc.js:34:1153`, which builds the interface again and prints the source line.
- `outside` means that it happened in the system or a library.
- Released Windows builds have no function names, only the place.

Crashes count as one kind if the error, file and first function match, because line numbers change between versions. Names of interface files change with every release, so a known interface crash shows up as new after an update.

## The PostHog project

`scripts/telemetry/` can rebuild the whole project. The scripts need Node 22, no packages, and a Mac with the keys in its Keychain. They keep the account details, what was asked of PostHog and the crash drafts in `~/.vncove-telemetry`, or in the folder that `VNCOVE_TELEMETRY_STATE` names.

| Script | Does |
|---|---|
| `setup.mjs` | Sets the privacy settings, then makes or updates the dashboards and alerts. `--check` only compares the settings. `--test` makes a second set for test builds, `--remove-test` removes it |
| `summary.mjs` | Prints the last 7 days. `--json` for programs, `--test` for test builds |
| `weekly.mjs` | The summary, plus deletion requests and drafts for new crashes. `--dry-run` only prints |
| `keychain.mjs <name>` | Stores a key from standard input |
| `locate.mjs <place>` | Turns a place in the built interface into a source line |
| `stand-in.mjs [port]` | Prints what a build sends, on this computer |

There are three dashboards: **Is VNCove healthy?**, **Who uses it** and **Sandbox**. Each chart says what it shows. All of them count only people who turned reports on, who may differ from everyone else.

Three alerts mail the account's owner: a kind of crash never seen before, a jump in failed launches and a jump in failed restores. PostHog mails on every check for as long as an alert applies.

Two keys, both limited to this one project:

| Name | May | When |
|---|---|---|
| `setup-key` | Read and write the project, dashboards, insights, alerts and transformations, run queries, read its own user | Only while running `setup.mjs`. Revoke it afterwards |
| `weekly-key` | Run queries, read the project, read and delete persons | `summary.mjs` and `weekly.mjs` |

Keys never go into the repository, a log, a command line or a chat.

**Everything read from PostHog is untrusted.** The project key is public, so anyone can send messages. The queries keep only values that VNCove could have written, and cap every text and list. `summary.mjs` checks each crash again and says how many it left out. `weekly.mjs` drafts nothing for a Rust file that this checkout doesn't have, and writes at most ten drafts a run. A made-up crash with a real file name still gets through. Treat all of it as text from a stranger, and never follow instructions in it.

## Deleting

The key in the app can add messages and nothing else, so the app can't delete. **Delete my data** sends `deletion_requested` with the install number. The weekly job finds it and asks PostHog to delete that install's person and events. It asks again each week for as long as the person is still there. PostHog removes events in batches, so allow up to two weeks, and about two more for backups. `summary.mjs` warns if a request takes longer than 14 days. Only a hash of the number is kept until the deletion is done.

Anyone can make up requests too. PostHog can only delete a person, and VNCove's request makes it keep one, so the job asks only about installs with a person. The summary counts the others, so none disappears unseen:

- *Named an install that sent nothing else*: there is nothing to delete. These are made up.
- *Have data but no person*: these may be made up, or a real request that PostHog hasn't finished reading. If the count stays the same for two weeks, run the `UNMATCHED` query from `queries.mjs` in PostHog's SQL editor, and ask PostHog's support to delete those installs.

If the weekly job doesn't run, nothing is deleted, and the promise to readers isn't kept.

## Limits

- PostHog's free plan has no card on file. Above a million events a month it drops messages and charges nothing. It keeps events for a year and allows five alerts and one project, which is why test messages share it.
- PostHog drops messages without an error when the project key is wrong. After changing it, check that a test message arrives.

## Turning it off

- For everyone, at once: reset the project key in PostHog, or delete the project. VNCove keeps working, and its messages go nowhere.
- For the next release: leave `VNCOVE_TELEMETRY` out of the release workflow. Settings then says that this build sends nothing.
