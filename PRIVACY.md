# Desktop privacy

VNCove stores library records, reading history, settings, covers and backups on your device. Managed imports can copy game files. Existing game folders and backups may also be in locations synchronized by your operating system. No account is needed. Fonts ship with the app.

- **Import:** local analysis and duplicate checks do not require VNDB. Match titles sends the displayed candidate strings, which may come from file and folder names. The name of the folder around the game is one of them only if the game’s own folder and files give no title, or only a version or platform such as “v1.2”. VNCove leaves out the names of home folders, disks, cloud storage accounts and system folders such as Downloads, any folder named after your account, and any folder name with an @. Search sends the edited query instead. Choose Continue without a result for a manual import. Batch import matches the imported titles on VNDB afterwards unless you untick that box.
- **Game details:** Auto-match sends the saved title and candidates inferred from game files and can update the title and link a match. Linking, refreshing and viewing related metadata can request VNDB IDs, cover images or character data from VNDB and its image service. Metadata and images can be cached locally. If the title has no itch.io or Patreon address yet, linking also saves the one VNDB lists. Avoid linking if you do not want these requests. After importing Spark saves, VNCove looks up the new titles on VNDB the same way, unless you untick **Find covers and details on VNDB afterwards**.
- **Updates:** checking versions requests configured pages, including itch.io and GitHub. That includes an address that linking to VNDB saved. Automatic checks default off. Do not enter private links or URLs containing credentials.
- **Game downloads (preview):** choosing to download a game contacts itch.io, using the page saved for the title, whether you entered it or VNDB listed it.
- **Runtimes:** installing a runtime from the catalog downloads it from renpy.org. Register an existing local SDK instead to avoid that download.
- **Windows web view:** the Windows app draws its interface with Microsoft Edge WebView2. WebView2 includes Microsoft Defender SmartScreen and collects and sends information to Microsoft as described in the [Microsoft Privacy Statement](https://privacy.microsoft.com/privacystatement). The [diagnostic data setting in Windows](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy) controls the optional part. If WebView2 is missing, the installer downloads it from Microsoft.
- **Spark preview:** sync can copy save files, game folder names and conflict snapshots between local storage and iCloud Drive. Apple and your iCloud settings govern cloud copies. Keep independent backups before testing.
- **Crash reports and usage counts:** both are off until you turn them on. [What they hold](#crash-reports-and-usage-counts).

Sites you contact can receive your IP address and request details. External links follow their own policies. Launched games can't connect to the network themselves unless you allow it for a title or turn its sandbox off; then they can contact anyone. On macOS, a game can still open a web page in your browser and send data out that way. See the [threat model](docs/THREAT_MODEL.md) for the limits. Removing a library entry is not a promise to erase backups, original files, cloud copies or third-party records. Review those separately. Redact personal paths, game titles and tokens from support requests. See [private reporting](SECURITY.md).

## Crash reports and usage counts

VNCove sends neither unless you turn it on. Each has its own switch, in the first setup screen and in Settings under Privacy, and both start off. Settings can show you the last messages exactly as they were sent.

- **Every message** has VNCove's version, your system and its main version, the processor type, the hour, and a random install number. VNCove makes that number when you turn reports on, and removes it when both switches are off. It isn't derived from your computer. Messages from one install share it, so they can be counted together.
- **Crash reports** say what kind of error it was and where in VNCove's own code it happened. They leave out the error's text, because that can hold file names.
- **Usage counts** say that VNCove was opened, whether it had closed unexpectedly the time before, that a part such as Save Manager was opened, and whether imports, launches, the sandbox, backups, restores and game updates worked. Each names the engine, such as Ren'Py, and if it failed, a fixed error code.
- **Never sent:** titles, developers, VNDB IDs, file or folder names, your name or your computer's, saves, screenshots, notes, journal entries, searches, play time or anything from inside a game.

Messages go to [PostHog](https://posthog.com/privacy), a statistics service, which stores them in the EU. Its terms also let it and its suppliers process data in other countries. Like any website, PostHog receives your IP address with each request. VNCove's project is set to discard the address and not to look up where you are. PostHog also records when each message arrives, to the second. It keeps messages for a year.

Messages wait on your computer until they can be sent, at most 50 of them and for at most seven days. Turning a switch off removes the ones it would have sent.

**Deleting what was sent:** choose **Delete my data** in Settings under Privacy. VNCove turns both switches off, removes everything about reports from your computer, and sends one last message that asks for everything with your install number to be deleted. That takes up to two weeks, and about two more until PostHog's backups are gone too. If you only turn the switches off, VNCove asks whether to delete as well, because afterwards nothing says which messages were yours.

**The note about a crash:** even with both switches off, VNCove notes on your computer that it is running, and where in its code it crashed. That is how it can ask at the next start whether you want to report it. The note has no error text and is never sent. VNCove deletes it when it closes normally, and otherwise at the next start.

**Report a problem**, in Help and in Settings, sends nothing itself. It prepares a text that you can read and change, and opens GitHub in your browser, where you post it from your own account. Everyone can read it there.

## Contact

Send privacy questions to [hellovncove@gmail.com](mailto:hellovncove@gmail.com). If you can’t use **Delete my data**, for example because VNCove no longer opens or you removed it, email the same address to ask for deletion. Include your install number if you still have it: it is in `reports/reports.json` in VNCove’s data folder. Without it, nothing says which messages were yours.
