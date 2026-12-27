# Threat model

What VNCove's sandbox stops and what it doesn't. No sandbox is a guarantee. It lowers the damage a harmful game can do; it doesn't make an untrusted game safe to open.

## What it is for

A visual novel is a program, and it can do anything the reader can. VNCove assumes that a game, or an archive it came in, may be harmful, and tries to keep it from:

- reading documents, saved passwords, browser data, other games and VNCove's library
- changing or deleting anything outside its own folder and its sandbox folder
- using the network, unless the reader allows it for that title
- getting another program to act for it, or staying behind after it closes

Every title starts sandboxed and offline. Few visual novels need a connection, and without one a game can open no connection of its own to send anything out. On macOS one route remains: a game can ask the system to open a web page in your browser, which runs outside the sandbox and can carry data out even with the network off (see [macOS](#macos)). The sandbox and the network are per-title choices on the title's page. If the sandbox can't start, the title doesn't open, and VNCove says why.

A title may read its whole folder, so that folder must hold nothing else. VNCove refuses to sandbox a title kept directly in a shared place, such as Downloads, a temporary folder, a whole drive, the library folder or a system folder.

What a title may write depends on its engine. Ren'Py, Godot, Unity and newer RPG Maker (MV and MZ) titles write only to their save folder and their sandbox folder, and the rest of their own folder is read-only. Older RPG Maker, KiriKiri, TyranoBuilder and unknown titles keep saves beside the game, so they can change their whole own folder. Ren'Py games that change their own files as part of the story run from [a private copy](#games-that-change-their-own-files). The title's page says which applies.

## Out of scope

- Flaws in the operating system, its graphics drivers or its sandbox. A game that exploits one gets out.
- A title whose sandbox the reader turned off.
- Games started outside VNCove.
- Programs already running on the computer with the reader's rights.
- What a game does with its own files and saves, including damaging them. Save history and backups are kept where it can't write.
- Heavy use of the processor, memory or disk.

## How each system does it

VNCove starts a second copy of itself for each launch. It applies the sandbox and holds the game before its first instruction until the system confirms that the sandbox is in place. It tells the game to begin only after VNCove has answered, and ends it if VNCove gives up on the launch.

A game can start VNCove's own program inside its sandbox, but it doesn't open there. On Windows it reads a text aloud if asked to; otherwise it ends at once, whatever the game passes to it.

When the game closes, VNCove ends what it started. A game that restarts itself gets 10 seconds to reappear on macOS and Windows; there, any part of it that has a window counts as the game still running, inside the same sandbox. On Linux everything ends at once, so a restarting game just closes.

### macOS

A Seatbelt profile that refuses everything not listed. Chosen because the profile is inherited by everything the game starts and can't be removed from inside. App Sandbox needs the game's own developer to opt in. Seatbelt has no public documentation, so a macOS update could break it; the title would then not open.

- Files: reads the system, its own folder and its runtime. Writes only the folders described above.
- No Apple events, clipboard, camera, microphone or screen recording, and no typing or clicking in other programs. But a game can ask macOS to open a web page or another installed app, which then runs outside the sandbox. A web page opens in the reader's normal browser, so a game could use it to send out what it can reach even when its network is off. The change that would stop this also stopped some ordinary games from starting in testing, so this version leaves it open. A program the game wrote itself can run, but only inside the same sandbox. In the test, an app in the game's sandbox folder didn't open outside it.
- With the network allowed, it reaches the internet and other devices on the local network, over IPv4 only. It opens no connection to a program on this computer, under any of its names or addresses. Messages it broadcasts to the whole local network can still arrive at programs here that listen for them; no answer comes back. IPv6 stays blocked because Seatbelt can't tell every IPv6 form of this computer's addresses from the internet. Online features fail on a network that has only IPv6.
- Games built only for Intel Macs run through Rosetta inside the same sandbox. For that, every game may read one more system file, Rosetta's own program. It holds nothing private, and games can't change it.
- A game can change the Mac's volume and choose another sound output. This was tested on macOS 14.0.

### Windows

One AppContainer for each title, inside a job object. A restricted or low-integrity token was rejected because it can still read all of the reader's files. The game starts paused and runs only after Windows confirms its container.

Windows doesn't create a process in an AppContainer for a program that can be loaded at only one address, as many Ren'Py launchers are. VNCove creates such a program outside, held, and moves it into the container before its first instruction. A test compares the result with a process that Windows contained itself, and the hostile test game runs both ways. Such a title can't start a second program of that kind, so if it restarts itself, it just closes. In older Ren'Py games, such as those made with 6.99, the program beside the `game` folder only starts a second one, so VNCove opens that one directly.

Windows let the test game make no junction (folder link) to a private folder. VNCove doesn't rely on that and refuses to follow links itself.

- Files: opens only the system's own files and the folders VNCove grants that title. VNCove adds these permissions to the title's folders. A runtime folder stays readable to every title that has used it. A title in a folder whose permissions the reader may not change, such as one an administrator made, doesn't open sandboxed.
- The job object blocks system settings, log-off and other programs' windows, and ends every process with the game.
- **The clipboard isn't protected.** A game may read what the reader copies while it runs, and change it, such as swapping a copied address for another. The title's page says so.
- With the network allowed, it reaches the internet, but no other device on the local network and nothing on this computer.
- Titles on drives without file permissions, such as exFAT, don't open sandboxed.

### Linux

[Bubblewrap](https://github.com/containers/bubblewrap) namespaces with a minimal set of system folders, plus a system call filter. Chosen because Flatpak uses it, it needs no administrator rights, and distributions package it. It has to be installed.

- Files: its own folder and its sandbox folder, writable as described above, and read-only system folders. The rest isn't there at all.
- Sound goes through a filter that allows playback only. Direct access to the sound server would allow recording, and loading modules outside the sandbox.
- **X11 is a gap.** Programs that use X11 can watch and type into each other's windows. Many games need it, so VNCove shares it whenever the session has it, and shows the title as “Sandboxed, with a gap”. On an X11 desktop that covers every window. On Wayland it covers the programs that still use X11. Only a Wayland session without X11 closes the gap.
- With the network allowed, the game also reaches programs on this computer. That includes X11 when it listens on the network, which VNCove then shows as the same gap.
- The clipboard isn't protected. A game may read or change it. The title's page says so.
- Ubuntu 23.10 and later stop most programs from creating a sandbox. Until Bubblewrap is allowed to, sandboxed titles don't open there, and VNCove says why. The install guide shows the step.
- Game controllers, input methods and desktop notifications don't work inside.

### Self-voicing

Ren'Py can read a game's text aloud, through the speech that comes with the system.

- **On macOS it may have no sound in the sandbox.** It was silent on macOS 14.0, 26.6.2 and 27.2.1, but spoke on 15.6.1, which loads its voices straight from system files. Otherwise macOS keeps its voices in app extensions, and a program normally reaches them through the service that manages every app extension. That service also lists the extensions of all the reader's apps and takes new ones, which macOS then runs outside the game's sandbox. It can't be opened for speech alone, so VNCove keeps it closed. If a game stays silent, turning off its sandbox fixes that, but then nothing limits the game.
- On Windows, Ren'Py's own script can't start in the sandbox, because Windows' script host first wants to change the reader's settings. VNCove gives the game a program of its own instead, which speaks inside the same sandbox and has no more rights than the game. For that, every sandboxed game may read VNCove's program file, as it may anything in Program Files. Windows picks the voice, not the game, and the game's voice volume doesn't change it. Games made with Ren'Py 6.99, such as Doki Doki Literature Club, don't know this way, so there the script only shows an error.
- On Linux it works if eSpeak is installed. Ren'Py looks for a program named `espeak`.

### Wine and CrossOver

Not contained. Wine gives a game the reader's whole home folder and shares one server between programs. A title that needs Wine doesn't open while its sandbox is on.

## Games that don't work sandboxed

### Games that change their own files

Doki Doki Literature Club changes files in its own `characters` folder as part of the story, and won't start where it can't write. In the sandbox, VNCove runs such a game from a private copy in its own data folder. The installed game stays read-only and unchanged. Only Ren'Py games with a `characters` folder of `.chr` files get a copy.

- The game may change its copy and its sandbox folder, and nothing else.
- Before every launch, VNCove reads every file and makes the copy the same as the installed game that the reader approved. Changed scripts, archives and programs are put back, and added ones are removed. So what runs is what was approved, and a change in the copy never needs a question. If the copy can't be made to match, the game doesn't start.
- Only plain data files keep their changes between launches: text, pictures, sound, saves and the character files, outside the engine's own folders. A file that is a link, a program or marked executable is never kept.
- These changes are part of the reader's progress. They move into the new version after an update, and Save history keeps and restores them, unless they are over 16 MB. **Export progress** doesn't include them. **Reset the copy** on the title's page puts the files back as installed, after a safety copy. If the changes are too large for one, VNCove says so and asks again. **Remove title** leaves the copy on the disk, and **Remove title and all data** deletes it.
- On a Mac disk that supports it, and on Linux file systems with the same feature, the copy shares its space with the installed game. Elsewhere it takes as much space as the game. VNCove says so before the first launch.
- Windows starts no program with a path of 260 characters or more. VNCove keeps the copy's own path short, and says so if a title's folders still make it too long. A game may also fail to open some of its files by such a path.
- With the sandbox off, the game runs from its installed folder and changes that. The copy and its progress stay as they were for when the sandbox is on again.

A Ren'Py game that writes to its own folder in another way still runs only with its sandbox off, where nothing limits it.

RPG Maker MV and MZ games for Mac don't start in the sandbox either. They run on NW.js, a browser that sets up a sandbox of its own, and macOS doesn't allow one inside another.

## Approval before a launch

VNCove asks before a title's first launch and again when its files change. The answer belongs to a list of SHA-256 hashes of the title's files, kept where neither a contained game nor an import can write. This is the same on every system, for notarized Mac apps too.

VNCove reads every file again before each launch. It doesn't go by sizes, dates or other signs that a file is unchanged, since a game can write to some of these files. On an Apple silicon Mac, 5.6 GB in 11,600 files take 1 to 2 seconds. A slow drive takes as long as it needs to read the whole game once, and a private copy adds its own files.

With the sandbox off, a game can write to its own folder, so VNCove may ask again after that. Some Ren'Py games rewrite Python's compiled files (`.pyc`) there on their first start, if their sources have other dates than these files expect. Python runs them, so VNCove can't let them change unseen. A Ren'Py 8 game that was tried ignores Python's setting against writing them (`PYTHONDONTWRITEBYTECODE`).

From this check until the game runs, nothing else in VNCove changes the title. A sandboxed title that is still open, or has left something running, can't be opened again.

VNCove adds files of its own, such as fonts, only after the reader's yes.

Files that change while the reader plays don't ask again, as long as they are plainly saves: files with a save or picture extension in the engine's save folder, the numbered saves that older RPG Makers and Tyrano keep beside the game, and Ren'Py's logs outside the folders with the game's own scripts. A script, a program, a file marked executable, a link or anything VNCove doesn't know asks, wherever it turns up. So a game that keeps other files in its own folder, or that runs with its sandbox off and changes itself, asks again after such a change.

A save isn't harmless data. Ren'Py saves are Python pickles and older RPG Maker saves are Ruby Marshal data, and both can carry code that the game runs when it loads them. So a harmful save can act in a title that was approved before. The sandbox is what limits it then, not the question.

Ren'Py 7.6, 8.1 and newer sign each save, and ask before they load one signed elsewhere. Each sandbox has its own signing key. VNCove adds the public keys that the reader's own Ren'Py already trusts, so their earlier saves load, and never passes on the reader's signing key. It adds no key the other way: a save made in a sandbox isn't trusted outside it. When Continue meets a save that the game would ask about, VNCove stops and leaves that question to the game's Load screen.

macOS quarantine and the Windows Mark of the Web only add a line to the prompt. Linux has no such mark. VNCove also looks at the name of every file and scans scripts for unusual commands, and says so when it couldn't check something. Links, special files and folders more than 64 levels down are not looked into. VNCove says so, unless a link leads to nothing, or to something in the game that is checked itself. The scan is a hint: it reads only plain-text scripts, misses anything hidden or compiled, and finding nothing says nothing about the game.

The question can be turned off in Settings. That doesn't change the sandbox.

## VNCove itself

Imports, saves, translations and updates are read by VNCove outside any sandbox. It never runs code from them: Ren'Py pickles are parsed without creating objects, and archives can't write outside their folder.

VNCove has the reader's full rights, so a link in a game's folder must not lead it elsewhere. Everything it does in a title's folder or sandbox goes through one layer (`src-tauri/src/game_files.rs`) that starts at the title's own folder and refuses links and junctions at every level below it. A build check rejects file access that goes around it. For a sandboxed title, VNCove reads and deletes saves only in the title's sandbox and its own folder.

[Crash reports and usage counts](TELEMETRY.md) are off unless the reader turns them on. The switches, install number and waiting messages are files in VNCove's own data folder, which a sandboxed title can't read or change. A title with its sandbox off can, as with everything else the reader owns. VNCove checks every message again before it sends it, and almost everything in one has to be a word from a fixed list or a number. The exception is where a crash happened. Those file and function names are checked by their form only, so a program that can change the files could put a short text without spaces there. Such a program already has the reader's rights and could send anything itself. The key in the app is public and can only add messages, so anyone can send made-up ones. The dashboards ignore those that VNCove couldn't have written, but they can't recognize a well-made fake.

## What the sandbox blocks

`src-tauri/tests/containment.rs` launches a harmless program through the same code as a real game. It tries each attack on files made for the test. Each attempt first has to succeed with the sandbox off, so that a refusal means something. A result covers only the attempts in the test, and not every system or engine was tried.

| Check | macOS 27 (Apple silicon) | Windows 11 (Arm) | Ubuntu 22.04 (x64) and 24.04 (arm64) |
| --- | --- | --- | --- |
| Read or change files outside its folders | Blocked | Blocked | Blocked |
| Reach VNCove's data, approvals or other titles | Blocked | Blocked | Blocked |
| Network off | Blocked | Blocked | Blocked |
| Network on: connect to programs on this computer, over TCP and UDP, by every name | Blocked | Blocked | **Open** |
| Act through another program | **Open** for web pages and installed apps (see note); Apple events and launchd jobs blocked | Scheduled task and WMI blocked; web pages and apps not tested | Not tested, except that it couldn't stop another program |
| Change the installed game, or anything else outside its private copy | Blocked | Blocked | Blocked |
| Hide a change to its own folder or private copy from the next launch | Noticed | Noticed | Noticed |
| Read or change the clipboard | Blocked | **Open** | Not tried |
| Stay behind after closing | Stopped | Stopped | Stopped |
| Run on after VNCove gives up on the launch | Stopped | Stopped | Stopped |
| Use links to make VNCove read or delete elsewhere, or change permissions there | Refused | Refused | Refused |

Note on "Act through another program" on macOS: a game can ask macOS to open a web page or another installed app, and that app runs outside the sandbox. The change that would stop this also stopped some ordinary games from starting, so this version leaves it open; see the [macOS](#macos) section. In the test, an app in the game's sandbox folder didn't open outside the sandbox. Opening a web page or an installed app was not tested on Windows or Linux.

Report a way out privately. See [SECURITY.md](../SECURITY.md).
