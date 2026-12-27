# VNCove UI and workflow map

A reference for where each screen, tab and modal lives. Routes are declared in [`src/App.tsx`](../src/App.tsx). Controls for engine features appear only when the title's engine sets the matching capability flag; see the [engine guide](ENGINE_MODULES.md#capability-flags).

## Icons

Icons are SVG components in [`Icons.tsx`](../src/components/Icons.tsx). The [icon rules](../AGENTS.md#app-icons) say where a shape may come from.

## 1. Application map

```mermaid
flowchart TD
    Start([Application launch]) --> CheckSetup{Setup completed?}
    CheckSetup -- No --> Wizard[SetupWizardModal]
    Wizard --> Library
    CheckSetup -- Yes --> Library

    subgraph shell [Sidebar]
        NavLibrary[Library]
        NavJournal[Journal]
        NavSettings[Settings]
        NavHelp[Help]
        Collections[Collections]
    end

    NavLibrary --> Library["/ Library"]
    NavJournal --> Journal["/journal Journal"]
    NavSettings --> Settings["/settings Settings"]
    NavHelp -.-> HelpModal[AppHelpModal]
    Collections -.-> CollectionEditor[CollectionEditorModal]

    Library --> GameDetail["/game/:id GameDetail"]
    Library -.-> ImportModal
    Library -.-> ICloudPullModal
    Library -.-> UpdateWizard

    GameDetail --> SaveManager["/game/:id/saves SaveManager"]
    GameDetail --> ArtShelf["/game/:id/art ArtShelf"]
    GameDetail --> MusicShelf["/game/:id/music MusicShelf"]
    GameDetail --> Translate["/game/:id/translate TranslateWorkflow"]
    GameDetail -.-> LaunchOverlay
```

## 2. Routes

| Route | Component | Purpose |
| --- | --- | --- |
| `/` | [`src/pages/Library.tsx`](../src/pages/Library.tsx) | The shelf of imported titles |
| `/game/:id` | [`src/pages/GameDetail.tsx`](../src/pages/GameDetail.tsx) | One title: launch, tabs and reading tools |
| `/game/:id/saves` | [`src/pages/SaveManager.tsx`](../src/pages/SaveManager.tsx) | Save slots, backups and the Spark comparison |
| `/game/:id/art` | [`src/pages/ArtShelf.tsx`](../src/pages/ArtShelf.tsx) | Extracted art gallery |
| `/game/:id/music` | [`src/pages/MusicShelf.tsx`](../src/pages/MusicShelf.tsx) | Extracted soundtrack and playback |
| `/game/:id/translate` | [`src/pages/TranslateWorkflow.tsx`](../src/pages/TranslateWorkflow.tsx) | Batch translation workflow |
| `/journal` | [`src/pages/Journal.tsx`](../src/pages/Journal.tsx) | Reading sessions and habits across the library |
| `/settings` | [`src/pages/Settings.tsx`](../src/pages/Settings.tsx) | App configuration |

## 3. Sidebar

Defined in [`src/components/Sidebar.tsx`](../src/components/Sidebar.tsx).

- **Library**, **Journal** and **Settings** navigate to their routes. The Journal entry shows a live dot while a title is running and a streak chip.
- **Help** opens the keyboard shortcut reference (`AppHelpModal`).
- **Collections** lists user-defined collections with title counts. Selecting one filters the library; **New collection** opens `CollectionEditorModal`.

## 4. Screens

### Library (`/`)

- Grid and list view modes.
- Search, status and collection filtering.
- Import one title (`ImportModal`) or a collection (`BatchImportModal`), **Import Spark saves** (`ICloudPullModal`, on macOS with Spark sync turned on) and update checks (`LibraryUpdatesDialog`, `UpdateWizard`).

### Game detail (`/game/:id`)

The header shows the cover, title, engine and status chips, the launch and Continue actions, and reading estimates. Launching shows `LaunchOverlay`.

| Tab | Content |
| --- | --- |
| Overview | About the story, quick facts, themes and tags, VNDB details, and story progression with reading velocity |
| Characters | Cast list with spoiler controls ([`CharactersPanel`](../src/components/CharactersPanel.tsx)) |
| Routes & Endings | Scanned or manual routes, progress and the choice guide ([`RoutesPanel`](../src/components/RoutesPanel.tsx), `ChoiceGuide`, `RouteScanDialog`) |
| Reading Journal | Sessions for this title, with notes |
| Reading Tools | Entry points to translation, the Art Shelf and the Music Shelf. Shown only when the engine supports at least one of art, fonts, translation or music |
| Game settings | Sources and installs, version retention, launch options and Ren'Py tweaks, VNDB linking, editable details and notes |

### Save Manager (`/game/:id/saves`)

- List and grid views.
- Filters by kind: manual, auto, quick, backup, persistent and other.
- For Ren'Py titles, [`SaveHistory`](../src/components/SaveHistory.tsx) keeps earlier versions of each save.
- For Ren'Py titles on macOS with save sync turned on, **Compare & sync** pairs each local slot with its synced copy and offers a choice for each one.

```mermaid
sequenceDiagram
    actor User
    participant UI as SaveManager
    participant IPC as Tauri commands
    participant Cloud as iCloud Drive Spark folder
    participant Local as Local save folder

    User->>UI: Opens Compare & sync
    UI->>IPC: get_spark_slot_diffs
    IPC->>Local: Scan local slots
    IPC->>Cloud: Scan Spark slots
    IPC-->>UI: Paired slots with time deltas
    User->>UI: Chooses a resolution for one slot
    UI->>IPC: resolve_spark_slot
    IPC->>Local: Copy the chosen save into place
    IPC-->>UI: Result
```

### Art Shelf (`/game/:id/art`)

- Browse by category, cast member or folder, with several sort orders and favourites.
- Layered character sprites and scenes are assembled from their parts.
- The lightbox ([`Lightbox`](../src/components/Lightbox.tsx)) shows full-size images.

### Music Shelf (`/game/:id/music`)

- Extracts the soundtrack and plays tracks in the app.
- Shows an explanatory empty state for engines without music extraction.

### Translate workflow (`/game/:id/translate`)

Steps: choose languages, scan scripts and translate, review the pack, install, ready to read.

### Journal (`/journal`)

- **Reading Log** tab: sessions grouped by day, with manual session logging and notes.
- **Habits & Trends** tab: daily goal, streak, the weekly strip and time per title.

### Settings (`/settings`)

Sections: Spoilers, Library folder, Appearance (Folio, Afterglow and Sakura themes), Text and button size, When a title opens, Privacy, Update checks, Cloud save sync (macOS), Ren'Py engine versions, Setup tour, and About.

## 5. Modals

| Component | Opened from | Purpose |
| --- | --- | --- |
| `SetupWizardModal` | First launch, or Settings | Welcome and report switches, spoiler preferences, library storage, save locations, cloud save sync (macOS), platform features |
| `AppHelpModal` | Sidebar Help, or the help shortcut | Keyboard shortcuts and reference |
| `ImportModal` | Library | Import a folder or ZIP with engine detection and sandbox options |
| `BatchImportModal` | Library | Import a collection of games at once |
| `VndbMatchModal` | Library and Game detail | Match a title with VNDB |
| `ReportProblemDialog` | Help, and Settings | Write a problem report to post on GitHub |
| `ICloudPullModal` | Library | Find titles with Spark saves in iCloud Drive |
| `UpdateWizard` | Library and Game detail | Review and apply an available update |
| `CollectionEditorModal` | Sidebar | Create, rename or delete a collection |
| `RouteScanDialog` | Routes & Endings tab | Review the routes found in the game files and choose which to track |
| `LaunchOverlay` | Any launch | Launch progress and session end |

## 6. Keyboard shortcuts

[`AppHelpModal`](../src/components/AppHelpModal.tsx) lists them in the app, and the [shortcuts page](https://vncove.github.io/vncove/docs/shortcuts.html) lists them for readers.
