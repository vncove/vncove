# Release checks

What to check before a VNCove release is published. `npm run test:verify` must pass first. Record the build, system and result of each check.

## Ren'Py on each system

Install the packaged build on macOS, Windows and Linux. On each one:

1. Import a game folder and a ZIP that has only compiled scripts.
2. Launch a game with its own launcher and one through a Ren'Py SDK.
3. Save, close the game and use **Continue**.
4. Back up a save, change it, restore the backup and load it in the game.
5. Use the library, journal, goals, reading estimates, characters, routes, Art Shelf and Music Shelf with the game.

`python3 scripts/test-renpy-history.py <sdk folder>` tests save history against the macOS Ren'Py 8.5.3 SDK.

For another engine, also check that the app bundle you select is the one that opens, that an RPG Maker title gets its name from `System.json`, and that save locations are labelled correctly with the sandbox on and off.

## Reading tools

Use the library, a title's tabs and Save Manager with only the keyboard, and with the system's screen reader. Then check the [spoiler controls](SPOILERS.md):

1. Try a fresh profile, existing preferences and damaged preferences. Look at visible text, accessible names, tooltips and media before and after loading.
2. Import a folder or ZIP and match it on VNDB. A hidden cover must not appear during matching or on the game page.
3. Open art and music links directly. Reveal a section, change tabs and titles, and check that other sections stay hidden. Check that saved preferences survive a restart.
4. Compare local and remote saves, including imported ones with revealing file names. Backup, restore and launch must still use the original names.

## Packages

- `npm run tauri build` fails if the Mac app's signature doesn't cover the whole app. macOS would call such a download damaged.
- Check what the `.deb` and `.rpm` ask for with `node scripts/check-linux-package.mjs <package>`.
- Scan the Windows installer with Microsoft Defender.
- Measure memory while VNCove is idle. About 245 MB is accepted for the public beta.
- Compare the [privacy statements](../PRIVACY.md) with what a clean install does, and check that the private address in [SECURITY.md](../SECURITY.md) reaches someone.

## Download links

The table in the [README](../README.md#download) names one version. Change it to the new version, in the text and every link, right after the release is published. Before that, the new links don't work yet. Then try each link on GitHub.

## License notices

Do this before every public build. Build from the locked dependencies: `npm ci`, and `Cargo.lock` unchanged. `npm run build` writes the frontend's notices to `dist/THIRD-PARTY-NOTICES.txt`, and Tauri's build hook adds the Rust crates for the target. To do the same by hand, run `node scripts/generate-notices.mjs --desktop` after a build, with `TAURI_ENV_TARGET_TRIPLE` set for a cross-build.

1. Check the target named in the file, and any warnings.
2. The list is a starting point, not a legal certification. Compare it with what each installer contains: native parts, copied code, nested license files and assets. Don't publish until gaps are resolved.
3. Check the copyright lines, and which license applies where a package offers a choice.
4. Keep the corresponding sources with each release. Check that the source of MPL-covered files is available, with any local changes.
5. Open the notices in Help with the network off.
6. Follow the notes about single packages in the [credits](../ACKNOWLEDGEMENTS.md#notice-review) when a dependency changes.

Check the rights to other people's work too:

- Confirm the [VNDB API](https://api.vndb.org/kana#usage-terms) and [data](https://vndb.org/d17) permissions separately for metadata, images, caching and any commercial use.
- Settle the rights for extraction, translation and promotional material with the rights holders or a lawyer.
- Keep the permission for the demo and each screenshot.
- Review [Ren'Py's license](https://www.renpy.org/doc/html/license.html) before bundling any runtime.

## Spark sync

Repeat these after a change to sync. Use a title you can lose, a Mac, and an iPhone or iPad. Note the versions of the app, both systems, Spark and Ren'Py. Back up both save folders outside iCloud Drive, and stop if you can't tell which title or folder is which.

1. Save on the Mac, close the game, sync and wait for iCloud. Load the save on the device. Repeat the other way, and after restarting both.
2. Check quick saves and autosaves. Compare again: unchanged saves stay as they are, and a title with a similar name isn't touched.
3. Change the same save on both sides. Cancel the comparison and check that both files are intact. Let each side win once, and restore the other from its conflict copy.
4. Pull an older save from the device by hand and compare the bytes.

Record a slow iCloud sync separately from a wrong result. Leave personal paths, account details and save contents out of reports.

Spark sync stays labelled a preview.
