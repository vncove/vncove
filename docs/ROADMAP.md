# Roadmap

What VNCove may add after the public beta. Nothing here has a date, and the order can change. [Issues](https://github.com/vncove/vncove/issues) track the work. The [engine guide](ENGINE_MODULES.md) says what each engine supports and where the gaps are.

## Engines

Engines made for visual novels come first, then general engines used with a visual novel framework.

1. **TyranoScript and TyranoBuilder.** Launch browser exports with a separate profile for each title. Find saves, read loose media, count dialogue, and build a choice guide from standard `.ks` commands. Continue and translation follow for tested games.
2. **KiriKiri/KAG.** Confirm native Windows launch and which saves belong to a title, then try a compatible runtime on macOS. Read loose KAG scripts and supported XP3 packages without changing them. Record which plugins and protected archives work.
3. **RPG Maker MV and MZ.** Reuse the browser launch from Tyrano. Handle each version's saves, and read dialogue, choices, portraits and music from standard events. Completion stays manual where plugins decide the outcome.
4. **Unity and Godot.** Add story and media tools for named visual novel frameworks, or from data a developer provides. The choice depends on what readers ask for and which games can be tested.

Before an engine is called supported, two real games must work, and unknown packages, missing runtimes and unsupported features must be handled. Support is recorded for each engine, package type and system. Adding an engine should also take one registration instead of edits across the app. Once a second engine has the full reading tools, a profile for a single title, with its package markers, launch arguments and save folders, may be possible without writing Rust.

## itch.io

Browse visual novels, connect your account, see the games you own, then download, import and update them, with your saves backed up first. The first job is to check what itch.io’s terms and API allow. All of it stays optional, and your library keeps working offline.

## Sandbox and accessibility

- **Wine games in the sandbox.** Wine and CrossOver titles open only with their sandbox off today. A private Wine setup for each title could change that.
- **Better Ren'Py self-voicing.** It works in the sandbox on Windows, and on Linux with eSpeak installed. It may have no sound in the sandbox on macOS, and has none in the Windows sandbox for old games made with Ren'Py 6.99. Turning off that game's sandbox fixes it, but removes its protection. The goal is self-voicing with the sandbox on, on all three systems, through either the system's speech or a VNCove self-voicing mod.

## Other ideas

- **Several releases under one title.** Keep a game’s chapters or episodes on one page, choose which to play, match each save to its release, and share notes, routes and reading time. Titles you already have could be grouped without moving or losing saves.
- **VNDB lists.** Sync reading status, ratings and finish dates with a VNDB account, and ask when the two differ.
- **More save sync.** Bring folder sync to Windows and Linux, and add WebDAV services such as Nextcloud.
- **Smaller packages for Spark.** Leave out the Windows, macOS and Linux programs that a phone can't use, and keep scripts, art, sound and fonts.
- **Translation.** Notice a script's language before translating, and delete packs from the app.
- **Wide artwork.** Show banners and logos from SteamGridDB, with the cover as fallback.

New library data uses small SQLite migrations, and online features stay optional.
