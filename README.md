# VNCove

Bring visual novels you own into one desktop library. Import a game folder or ZIP, launch the game and back up a save before a choice. Your library stays on your computer. No account needed.

## Download

VNCove 0.9.1 is a free public beta. Pick your computer to start the download:

| Your computer | Download |
| --- | --- |
| **Windows** 10 or 11 | [**Download for Windows**](https://github.com/vncove/vncove/releases/download/v0.9.1/VNCove_0.9.1_x64-setup.exe) (.exe) |
| **Mac** with an M1 chip or later | [**Download for Apple silicon**](https://github.com/vncove/vncove/releases/download/v0.9.1/VNCove_0.9.1_aarch64.dmg) (.dmg) |
| **Mac** with an Intel processor | [**Download for Intel Mac**](https://github.com/vncove/vncove/releases/download/v0.9.1/VNCove_0.9.1_x64.dmg) (.dmg) |
| **Linux:** Ubuntu or Debian | [**Download for Ubuntu and Debian**](https://github.com/vncove/vncove/releases/download/v0.9.1/VNCove_0.9.1_amd64.deb) (.deb) |
| **Linux:** Fedora | [**Download for Fedora**](https://github.com/vncove/vncove/releases/download/v0.9.1/VNCove-0.9.1-1.x86_64.rpm) (.rpm) |

Not sure which Mac you have? Open the Apple menu and choose **About This Mac**. “Chip” means Apple silicon, “Processor” means Intel. Macs need macOS 14 Sonoma or later. The Windows and Linux downloads are for 64-bit Intel and AMD computers.

The downloads aren’t signed yet, so your computer may warn you the first time you open VNCove. The [install guide](https://vncove.github.io/vncove/docs/install.html) shows what to click.

[Release notes](https://github.com/vncove/vncove/releases/tag/v0.9.1) · [All versions](https://github.com/vncove/vncove/releases) · [Build from source](CONTRIBUTING.md#development-setup)

![VNCove library showing game covers and reading progress](site/library.webp)

**Public beta.** Ren’Py is the main focus. Other engines vary by game and platform. Platform testing is still ongoing, so some features may not work on every system yet. Check the [known gaps](docs/ENGINE_MODULES.md#1-known-gaps) before relying on a particular feature. Keep a separate backup of saves you care about.

## Features

- Import one folder or ZIP, or a whole collection at once.
- Find, back up and restore saves, with a save history for Ren’Py.
- Keep a journal of reading time, notes and routes.
- Browse a game’s characters, art and music where the engine supports it, with spoiler controls.
- Add covers and descriptions from VNDB. Batch import does this unless you untick it.
- On a Mac, sync Ren’Py saves with Spark on iOS through iCloud Drive. This is a preview.

## Get started

Open VNCove and add a game you own. See the [user guides](https://vncove.github.io/vncove/docs/) for a walkthrough and [Privacy](PRIVACY.md) for details about optional network features. Crash reports and usage counts are off unless you turn them on.

## Sandbox

Games are programs, so VNCove starts each title in a sandbox that blocks the game’s own network connections: Seatbelt on macOS, AppContainer on Windows and Bubblewrap on Linux. The `.deb` and `.rpm` packages install Bubblewrap; with a build of your own, you install it yourself. The sandbox is built to keep a game away from your documents, passwords, browser data, other games and VNCove’s library. If it can’t start, the title doesn’t open and VNCove says why. You can turn off the sandbox or allow the network for one title. VNCove also asks before a title’s first launch and again when its files change, unless you turn that question off.

Ren’Py games that change their own character files as part of the story, such as Doki Doki Literature Club, run in the sandbox from a private copy, so the game you installed stays as it is. [More about these games](https://vncove.github.io/vncove/docs/engines.html#own-files).

Know the limits before your first game:

- No sandbox is a guarantee. It doesn’t make an untrusted game safe to open, so open only games you trust.
- On a Mac, a game can ask the system to open a web page or another installed app, which then runs outside the sandbox. That way it can send data out even with the network off.
- Wine and CrossOver games, and some others, open only with the sandbox off.
- On Windows and Linux a game can read and change your clipboard. Wherever X11 is in use, which includes most Linux desktops, it can also watch and type into other windows that use X11.
- Ren’Py’s self-voicing works in the sandbox on Windows, and on Linux with eSpeak installed. It may have no sound in the sandbox on macOS, and has none on Windows for old games made with Ren’Py 6.99. To fix that, turn off that game’s sandbox, which removes its protection.

The [threat model](docs/THREAT_MODEL.md) has the other limits.

## Report a problem

In VNCove, choose **Help → Report a problem**. It fills in your version and system, and you read, change and post the report yourself.

[Search existing issues](https://github.com/vncove/vncove/issues) or [file a bug](https://github.com/vncove/vncove/issues/new?template=bug_report.yml). Include your VNCove version, operating system, game engine if known, steps to reproduce and what you expected. Remove personal paths and account details. Leave out games and save files. [Report vulnerabilities privately](SECURITY.md).

For privacy questions and other things that shouldn’t be public, email [hellovncove@gmail.com](mailto:hellovncove@gmail.com). Bugs still go to GitHub issues.

## Contribute

See the [contributor guide](CONTRIBUTING.md), [roadmap](docs/ROADMAP.md) and [code of conduct](CODE_OF_CONDUCT.md).

## License

VNCove is source-available under the [PolyForm Noncommercial License 1.0.0](LICENSE). Commercial use needs separate permission. See [credits and third-party notices](ACKNOWLEDGEMENTS.md).
