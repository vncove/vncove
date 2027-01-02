# Changelog

All notable changes to **VNCove** are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

- **Delete my data** becomes available as soon as the first report is sent, without leaving Settings.

## [0.9.1] - 2026-12-30

Mostly fixes for importing games and syncing with Spark.

### Spark (preview)

- Choosing Spark’s top folder for sync finds the `Saves` folder inside. A folder that has games with saves itself is still used as it is, and VNCove says so if there are saves in both.
- A game you add after its Spark saves joins the title that has them, instead of becoming a second one. VNCove copies and checks the saves first. If that fails, the title and the game’s folder stay as they were and VNCove says why. If a file can’t be put back, VNCove says where its copy is. Batch import shows which title a game would join, and you can untick it. If both have a different save in the same slot, both are kept, one of them under backups.
- After an import, VNCove looks up the new titles on VNDB, unless you untick it.
- The import window has one scroll bar instead of two.

### Downloads

- Downloads have a **Cancel** button in the Spark import window.
- A download stops with an error after 45 seconds without data, or if it is far too slow or too large. A large download no longer fails just for taking long.
- What an interrupted download leaves behind is cleared at the next start.

### Library

- A folder that is already in the library isn’t added again. Batch import says so and goes on with the rest.
- Linking to VNDB no longer waits for a slow cover. It appears when it arrives.
- Linking to VNDB fills in a title’s itch.io and Patreon pages if you haven’t entered any.
- **Main menu** stays on one line on library cards.
- A game whose engine VNCove doesn’t recognize is imported whole, not just the one folder beside its program. An installer beside a game’s folder isn’t taken for the game.
- Batch import offers an RPG Maker MV game itself, not the `www` folder inside.
- VNCove says that a ZIP has a password as soon as you choose it, and batch import marks it in the list.
- RPG Maker games from before MV get the title in their `Game.ini` or `RPG_RT.ini` instead of their folder’s name.
- When looking for a title, `Game.ini`, `RPG_RT.ini`, `System.json` and README files are read only if they are no larger than 4 MB.

### Setup and opening games

- The spoiler choice in the setup tour stays selected when Settings is open behind it.
- **Open game** is red when VNCove asks before opening a game, so it is clear that you still have to press it.
- When a game needs a Ren’Py SDK you don’t have, VNCove names one that fits and downloads it with one button, then opens the game.
- The screen shown while a game runs uses much less of the processor.

### Reading tools

- **Habits & Trends** in the Journal no longer repeats the figures above it.
- **Developer tools** for Ren’Py games is set apart from the reading options. It no longer turns on skipping of unread text or changes other options.
- Every message about Apple’s translation languages names the same place to download them.

## [0.9.0] - 2026-12-28

The first public version, a public beta.

### Library

- Import game folders and ZIPs, one at a time or in bulk. Ren’Py is the main focus, and other engines vary by game and system.
- A journal for reading time, notes and routes.
- Characters, art and music for supported games, with spoiler controls.
- Covers and descriptions from VNDB. Batch import fetches them unless you untick it.
- Update checks on the release pages you save, and installing the update you download.

### Saves

- Find, back up and restore saves, with a save history for Ren’Py. Export your progress to move it to another computer.
- On a Mac, sync Ren’Py saves with a folder you choose, or with Spark on iOS through iCloud Drive (preview).

### Sandbox

- Titles run in a sandbox that blocks the game’s own network connections on macOS, Windows and Linux. VNCove asks before a first launch and again when files change.

### Ren’Py

- Many Windows-only games run on a Mac without Wine, using a Ren’Py 7 or 8 SDK.
- Games that change their own character files, such as Doki Doki Literature Club, run from a private copy. The installed game stays as it is, and **Reset the copy** starts the copy over.
- Change fonts, and on a Mac install translation packs. Machine translation needs macOS 15 or later, Xcode Command Line Tools and separate `.rpy` script files, which many released games don’t have.

### Privacy and feedback

- Crash reports and usage counts stay off unless you turn them on, during setup or in Settings under Privacy. They never hold titles, file names, saves or notes, and you can see the last messages sent and ask for everything to be deleted. [What they hold](PRIVACY.md#crash-reports-and-usage-counts).
- **Report a problem** drafts a bug report for you to read and post. VNCove also offers it after an unexpected close.

### Known limits

#### Sandbox

- No sandbox is a guarantee.
- Wine and CrossOver games, RPG Maker MV and MZ games for Mac, and some other games that write to their own folder open only with the sandbox off.
- On macOS, a game can ask the system to open a web page or another app outside the sandbox, and so send data out with the network off.
- On Windows and Linux a game can read or change your clipboard. Where X11 is in use on Linux, it can also watch and type into other windows that use X11.
- Older RPG Maker, KiriKiri, TyranoBuilder and unknown titles can change their whole folder, where they keep saves.
- Ren’Py’s self-voicing works in the sandbox on Windows, and on Linux with eSpeak installed. It may have no sound in the sandbox on macOS, and has none on Windows for old games made with Ren’Py 6.99. To fix that, turn off that game’s sandbox, which removes its protection.
- The [threat model](docs/THREAT_MODEL.md) has the full list.

#### Import and saves

- VNCove reads all of a game’s files before each launch, so large games on slow drives take longer to open. A private copy can take as much disk space as the game.
- You can’t cancel an import while it unpacks or copies, and a bulk import only stops after the current game. Quitting during an import can leave part of the game in your library folder.
- If VNCove doesn’t recognize a game and its program sits beside a single subfolder, it can import the subfolder and miss the program.
- Batch import of an RPG Maker MV game’s own folder takes the `www` folder inside and misses the game’s program. Use Add title for that game.
- An RPG Maker game can be named after a folder instead of its title.
- With the sandbox on, VNCove doesn’t find saves in the system’s usual folders from before you added the game.
- Two Ren’Py titles that share a sync folder can’t sync until you rename one.

#### Translation

- The scan misses some dialogue, such as text in single or triple quotes, text over several lines and `extend`.
- An imported translation map isn’t checked against the game. It may do nothing or cause an error, which turning the pack off undoes.

#### Downloads

- The downloads aren’t signed yet, so your computer asks you to confirm the first launch.
- Platform testing is still ongoing, so some features may not work on every system yet.
