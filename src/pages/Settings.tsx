import { confirmAction } from '../utils/confirm';
import { SpoilerPreferences } from '../components/Spoilers';
import { useEffect, useRef, useState } from 'react';
import { useLocation } from 'react-router-dom';
import { useLibraryStore } from '../stores/libraryStore';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import { RenpySdk, RenpySdkCatalogEntry, KeepOldVersionsPolicy } from '../types';
import { formatError, getPlatformName, isICloudSyncSupported, openInFileManager } from '../utils/paths';
import { showToast } from '../utils/toast';
import { THEME_META, ThemeId, useThemeStore } from '../stores/themeStore';
import {
  UI_SCALE_MAX,
  UI_SCALE_MIN,
  UPDATE_CHECK_INTERVAL_OPTIONS,
  UpdateCheckIntervalHours,
  useUiPrefsStore,
} from '../stores/uiPrefsStore';
import { IconCheck } from '../components/Icons';
import { PrivacySettings } from '../components/PrivacySettings';
import { formatCheckTime as formatLastCheck } from '../utils/libraryFilter';
import packageJson from '../../package.json';
import { SyncFolderNote } from '../components/SyncFolderNote';
import './Settings.css';

function tierLabel(tier: RenpySdkCatalogEntry['tier']): string {
  switch (tier) {
    case 'current':
      return 'Recommended';
    case 'durable':
      return 'Common builds';
    case 'bridge':
      return 'Mid 8.x';
    case 'legacy':
      return 'Ren’Py 7';
    default:
      return tier;
  }
}

export function Settings() {
  const { libraryPath, fetchLibraryPath, setLibraryPath, error, clearError, fetchGames } =
    useLibraryStore();
  const titleCount = useLibraryStore((s) => s.games.length);
  const activeThemeId = useThemeStore((s) => s.activeThemeId);
  const setTheme = useThemeStore((s) => s.setTheme);
  const uiScale = useUiPrefsStore((s) => s.uiScale);
  const setUiScale = useUiPrefsStore((s) => s.setUiScale);
  const minimizeOnLaunch = useUiPrefsStore((s) => s.minimizeOnLaunch);
  const setMinimizeOnLaunch = useUiPrefsStore((s) => s.setMinimizeOnLaunch);
  const [askUnverified, setAskUnverified] = useState(true);
  useEffect(() => {
    let live = true;
    safeInvoke<boolean | null>('get_ask_unverified')
      .then((on) => {
        if (live) setAskUnverified(on !== false);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  const changeAskUnverified = async (enabled: boolean) => {
    const previous = askUnverified;
    setAskUnverified(enabled);
    try {
      await safeInvoke('set_ask_unverified', { enabled });
    } catch (err) {
      setAskUnverified(previous);
      showToast(`Couldn’t save this setting: ${formatError(err)}`);
    }
  };
  const autoCheckUpdates = useUiPrefsStore((s) => s.autoCheckUpdates);
  const setAutoCheckUpdates = useUiPrefsStore((s) => s.setAutoCheckUpdates);
  const autoCheckUpdatesIntervalHours = useUiPrefsStore(
    (s) => s.autoCheckUpdatesIntervalHours
  );
  const setAutoCheckUpdatesIntervalHours = useUiPrefsStore(
    (s) => s.setAutoCheckUpdatesIntervalHours
  );
  const defaultKeepOldVersions = useUiPrefsStore((s) => s.defaultKeepOldVersions);
  const setDefaultKeepOldVersions = useUiPrefsStore((s) => s.setDefaultKeepOldVersions);
  const lastAutoUpdateCheckAt = useUiPrefsStore((s) => s.lastAutoUpdateCheckAt);
  const cloudSyncEnabled = useUiPrefsStore((s) => s.cloudSyncEnabled);
  const setCloudSyncEnabled = useUiPrefsStore((s) => s.setCloudSyncEnabled);
  const cloudSyncPlatform = useUiPrefsStore((s) => s.cloudSyncPlatform);
  const setCloudSyncPlatform = useUiPrefsStore((s) => s.setCloudSyncPlatform);
  const cloudSyncPath = useUiPrefsStore((s) => s.cloudSyncPath);
  const setCloudSyncPath = useUiPrefsStore((s) => s.setCloudSyncPath);
  const [sdks, setSdks] = useState<RenpySdk[]>([]);
  const [catalog, setCatalog] = useState<RenpySdkCatalogEntry[]>([]);
  const [sdkMsg, setSdkMsg] = useState<string | null>(null);
  const [downloadingVersion, setDownloadingVersion] = useState<string | null>(null);
  const [downloadProgress, setDownloadProgress] = useState<{
    message: string;
    pct: number | null;
  } | null>(null);
  const [pathCopied, setPathCopied] = useState(false);
  const [rescanningVersions, setRescanningVersions] = useState(false);
  const themeCardRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const handleRescanVersions = async () => {
    setRescanningVersions(true);
    try {
      const res = await safeInvoke<{
        scanned: number;
        updated: number;
        games: { id: string; title: string; version: string }[];
      }>('rescan_missing_versions', { force: false });
      if (res && res.updated > 0) {
        showToast(
          `Discovered versions for ${res.updated} title${res.updated === 1 ? '' : 's'} from disk!`,
          'success'
        );
        await fetchGames();
      } else {
        showToast(
          `Scanned ${res?.scanned ?? 0} title${res?.scanned === 1 ? '' : 's'} with missing versions. No new versions found on disk.`,
          'info'
        );
      }
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setRescanningVersions(false);
    }
  };

  const refreshSdks = async () => {
    try {
      const [list, cat] = await Promise.all([
        safeInvoke<RenpySdk[]>('list_renpy_sdks'),
        safeInvoke<RenpySdkCatalogEntry[]>('list_renpy_sdk_catalog'),
      ]);
      setSdks(list || []);
      setCatalog(cat || []);
    } catch {
      setSdks([]);
      setCatalog([]);
    }
  };

  useEffect(() => {
    fetchLibraryPath();
    void fetchGames();
    void refreshSdks();
  }, [fetchLibraryPath, fetchGames]);

  // A link can open the page at the Ren’Py versions, and again once the list makes the page longer.
  const { hash, key: linkKey } = useLocation();
  const catalogLoaded = catalog.length > 0;
  useEffect(() => {
    if (hash === '#settings-renpy-sdk') {
      document.getElementById('settings-renpy-sdk')?.scrollIntoView?.({ block: 'start' });
    }
  }, [hash, linkKey, catalogLoaded]);

  useEffect(() => {
    if (!isTauri()) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event');
        const un = await listen<{
          version: string;
          phase: string;
          done: number;
          total: number;
          message: string;
        }>('sdk-download-progress', (event) => {
          const p = event.payload;
          if (!p) return;
          const pct =
            p.total > 0 ? Math.min(100, Math.round((p.done / p.total) * 100)) : null;
          setDownloadProgress({ message: p.message, pct });
        });
        if (cancelled) un();
        else unlisten = un;
      } catch {
        /* browser */
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const handleBrowse = async () => {
    if (!isTauri()) {
      await setLibraryPath('/demo/Visual Novels');
      return;
    }
    try {
      const selected = await safeInvoke<string | null>('pick_library_folder');
      if (selected) {
        await setLibraryPath(selected);
      }
    } catch (err) {
      console.error(err);
      showToast(`Failed to open folder dialog: ${formatError(err)}`, 'error');
    }
  };

  const handleOpenFolder = async () => {
    if (!libraryPath) return;
    try {
      await openInFileManager(libraryPath);
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const handleCopyPath = async () => {
    if (!libraryPath) return;
    try {
      await navigator.clipboard.writeText(libraryPath);
      setPathCopied(true);
      window.setTimeout(() => setPathCopied(false), 2000);
    } catch {
      showToast('Couldn’t copy path', 'error');
    }
  };

  const handleRegisterSdk = async () => {
    setSdkMsg(null);
    try {
      const path = await safeInvoke<string | null>('pick_renpy_sdk_folder');
      if (!path) return;
      if (!await confirmAction(`Copy the SDK from ${path} into VNCove’s managed storage? The original folder stays in place.`, {
        title: 'Add local SDK', okLabel: 'Copy SDK', cancelLabel: 'Cancel', kind: 'info',
      })) return;
      await safeInvoke('register_renpy_sdk', { path });
      setSdkMsg('Ren’Py SDK registered.');
      await refreshSdks();
    } catch (e) {
      setSdkMsg(formatError(e));
    }
  };

  const handleDownloadSdk = async (version: string) => {
    setSdkMsg(null);
    setDownloadingVersion(version);
    setDownloadProgress({ message: `Starting Ren’Py ${version}…`, pct: null });
    try {
      const sdk = await safeInvoke<RenpySdk>('download_renpy_sdk', { version });
      showToast(sdk?.label ? `${sdk.label} installed` : `Ren’Py ${version} installed`, 'success');
      setSdkMsg(`Installed Ren’Py ${version}. To use it for a game, open that game’s page and go to Game settings → Options → Ren’Py version to run it with.`);
      await refreshSdks();
    } catch (e) {
      const msg = formatError(e);
      setSdkMsg(msg);
      showToast(msg, 'error');
    } finally {
      setDownloadingVersion(null);
      setDownloadProgress(null);
    }
  };

  const handleRemoveSdk = async (sdk: RenpySdk) => {
    setSdkMsg(null);
    try {
      const pinned = useLibraryStore.getState().games.filter(game => game.pinned_runtime === sdk.path);
      if (pinned.length) {
        const message = `Before removing this SDK, open the game’s page and choose another version under Game settings → Options → Ren’Py version to run it with. Used by ${pinned.map(g => g.title).join(', ')}.`;
        setSdkMsg(message);
        showToast(message, 'info');
        return;
      }
      if (!await confirmAction(`Delete VNCove’s managed copy of ${sdk.label}? Any original folder you added stays in place. Games using automatic runtime selection may need another SDK.`, {
        title: 'Remove SDK', okLabel: 'Delete managed copy', cancelLabel: 'Cancel',
      })) return;
      await safeInvoke('remove_renpy_sdk', { sdkId: sdk.id });
      setSdkMsg(`Removed ${sdk.label}.`);
      await refreshSdks();
    } catch (e) {
      setSdkMsg(formatError(e));
    }
  };

  const handleRemoveCatalogInstall = async (entry: RenpySdkCatalogEntry) => {
    if (!entry.installed_id) return;
    await handleRemoveSdk({
      id: entry.installed_id,
      label: entry.label,
      path: entry.installed_path || '',
    });
  };

  const lastCheckLabel = formatLastCheck(lastAutoUpdateCheckAt);

  return (
    <div className="settings">
      <header className="settings-head">
        <p className="settings-kicker">Preferences</p>
        <h1>Settings</h1>
      </header>

      {error && (
        <div className="settings-alert" role="alert">
          <p>{error}</p>
          <button type="button" className="btn-outline" onClick={clearError}>
            Dismiss
          </button>
        </div>
      )}

      <div className="settings-layout">
        <div className="settings-main">
      <div className="settings-stack">
        <section className="settings-block">
          <h2>Spoilers</h2>
          <SpoilerPreferences />
        </section>
        <section className="settings-block">
          <h2>Library folder</h2>
          <p className="settings-help">
            ZIP files are unzipped into this folder. Games that are already in a folder can stay where they are.
          </p>
          <div className="path-row">
            <input type="text" readOnly aria-label="Library folder" value={libraryPath || 'Not set'} className="path-field" />
            <button
              type="button"
              className="btn-secondary"
              onClick={() => void handleOpenFolder()}
              disabled={!libraryPath}
              title="Open library folder"
              aria-label="Open library folder"
            >
              Open folder
            </button>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => void handleCopyPath()}
              disabled={!libraryPath}
              aria-label={pathCopied ? undefined : 'Copy library folder path'}
            >
              {pathCopied ? 'Copied' : 'Copy'}
            </button>
            <button type="button" className="btn-secondary" onClick={handleBrowse} aria-label="Change library folder…">
              Change…
            </button>
          </div>
        </section>

        <section className="settings-block">
          <h2>Appearance</h2>
          <p className="settings-help">Choose VNCove’s colors.</p>
          <div className="theme-grid" role="listbox" aria-label="Theme">
            {THEME_META.map((t, index) => {
              const isActive = activeThemeId === t.id;
              const isFocusable = isActive || (!THEME_META.some((m) => m.id === activeThemeId) && index === 0);
              return (
                <button
                  key={t.id}
                  ref={(el) => {
                    themeCardRefs.current[index] = el;
                  }}
                  type="button"
                  role="option"
                  aria-selected={isActive}
                  tabIndex={isFocusable ? 0 : -1}
                  className={`theme-card${isActive ? ' is-active' : ''}`}
                  onClick={() => setTheme(t.id as ThemeId)}
                  onKeyDown={(e) => {
                    let nextIndex: number | null = null;
                    if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
                      nextIndex = (index + 1) % THEME_META.length;
                    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
                      nextIndex = (index - 1 + THEME_META.length) % THEME_META.length;
                    } else if (e.key === 'Home') {
                      nextIndex = 0;
                    } else if (e.key === 'End') {
                      nextIndex = THEME_META.length - 1;
                    }
                    if (nextIndex !== null) {
                      e.preventDefault();
                      setTheme(THEME_META[nextIndex].id as ThemeId);
                      themeCardRefs.current[nextIndex]?.focus();
                    }
                  }}
                >
                  <div
                    className="theme-preview"
                    style={{ background: t.colors.wall }}
                    aria-hidden
                  >
                    <div
                      className="theme-preview-window"
                      style={{ background: t.colors.paper }}
                    >
                      <div
                        className="theme-preview-sidebar"
                        style={{ background: t.colors.shelf }}
                      />
                      <div className="theme-preview-content">
                        <div
                          className="theme-preview-line"
                          style={{ background: t.colors.ink, opacity: 0.8 }}
                        />
                        <div
                          className="theme-preview-line short"
                          style={{ background: t.colors.ink, opacity: 0.35 }}
                        />
                        <div
                          className="theme-preview-chip"
                          style={{ background: t.colors.accent }}
                        />
                      </div>
                    </div>
                    {isActive && (
                      <div className="theme-active-badge">
                        <IconCheck size={10} strokeWidth={2.4} />
                      </div>
                    )}
                  </div>
                  <div className="theme-swatch-strip" aria-hidden>
                    <span
                      className="theme-swatch-dot"
                      style={{ background: t.colors.wall }}
                      title="Wall"
                    />
                    <span
                      className="theme-swatch-dot"
                      style={{ background: t.colors.paper }}
                      title="Paper"
                    />
                    <span
                      className="theme-swatch-dot"
                      style={{ background: t.colors.ink }}
                      title="Ink"
                    />
                    <span
                      className="theme-swatch-dot"
                      style={{ background: t.colors.accent }}
                      title="Accent"
                    />
                  </div>
                  <span className="theme-card-name">{t.name}</span>
                  <span className="theme-card-blurb">{t.blurb}</span>
                </button>
              );
            })}
          </div>
        </section>

        <section className="settings-block">
          <h2>Text and button size</h2>
          <p className="settings-help">Makes everything in VNCove larger or smaller. Games aren’t affected.</p>
          <label className="settings-scale">
            <span>Size</span>
            <input
              type="range"
              min={UI_SCALE_MIN}
              max={UI_SCALE_MAX}
              step={0.05}
              value={uiScale}
              onChange={(e) => setUiScale(Number(e.target.value))}
              aria-valuetext={`${Math.round(uiScale * 100)} percent`}
            />
            <span className="settings-scale-value">{Math.round(uiScale * 100)}%</span>
            <span className="settings-scale-ticks" aria-hidden>
              <span>{Math.round(UI_SCALE_MIN * 100)}%</span>
              <span
                className={Math.abs(uiScale - 1) < 0.01 ? 'is-default' : ''}
                style={{ '--at': (1 - UI_SCALE_MIN) / (UI_SCALE_MAX - UI_SCALE_MIN) } as React.CSSProperties}
              >
                100%
              </span>
              <span>{Math.round(UI_SCALE_MAX * 100)}%</span>
            </span>
          </label>
        </section>

        <section className="settings-block">
          <h2>When a title opens</h2>
          <label className="settings-check">
            <input
              type="checkbox"
              checked={minimizeOnLaunch}
              onChange={(e) => setMinimizeOnLaunch(e.target.checked)}
            />
            <span>Minimize VNCove while reading</span>
          </label>
          <p className="settings-help settings-help-tight">
            Hides VNCove’s window once the game is open.
          </p>
          <label className="settings-check">
            <input
              type="checkbox"
              checked={askUnverified}
              onChange={(e) => void changeAskUnverified(e.target.checked)}
            />
            <span>Ask before opening new or changed games</span>
          </label>
          <p className="settings-help settings-help-tight">
            VNCove asks before a game’s first launch, and again if its files change. When off, games
            open without asking, even ones you just downloaded.
          </p>
        </section>

        <PrivacySettings />

        <section className="settings-block" id="settings-update-checks">
          <h2>Update checks</h2>
          <p className="settings-help">
            Looks for new versions of titles that have a link to a page VNCove can check, such as
            itch.io or GitHub. It only tells you about them and never downloads anything itself.
          </p>
          <label className="settings-check">
            <input
              type="checkbox"
              checked={autoCheckUpdates}
              onChange={(e) => setAutoCheckUpdates(e.target.checked)}
            />
            <span>Check for updates automatically</span>
          </label>
          <label
            className={
              autoCheckUpdates
                ? 'settings-field settings-field-spaced'
                : 'settings-field settings-field-spaced is-disabled'
            }
          >
            <span>How often</span>
            <select
              value={autoCheckUpdatesIntervalHours}
              disabled={!autoCheckUpdates}
              onChange={(e) =>
                setAutoCheckUpdatesIntervalHours(
                  Number(e.target.value) as UpdateCheckIntervalHours
                )
              }
            >
              {UPDATE_CHECK_INTERVAL_OPTIONS.map((opt) => (
                <option key={opt.hours} value={opt.hours}>
                  {opt.label}
                </option>
              ))}
            </select>
          </label>
          <p className="settings-help settings-help-tight">
            {autoCheckUpdates
              ? lastCheckLabel
                ? `Last library check: ${lastCheckLabel}. The next automatic check runs while VNCove is open.`
                : 'No automatic check yet. The next one runs while VNCove is open.'
              : 'Automatic checks are off. You can still check from the library or a title page.'}
          </p>

          <label className="settings-field settings-field-spaced" style={{ marginTop: '16px' }}>
            <span>Old versions after an update</span>
            <select
              value={defaultKeepOldVersions}
              onChange={(e) =>
                setDefaultKeepOldVersions(e.target.value as KeepOldVersionsPolicy)
              }
            >
              <option value="ask">Ask me each time</option>
              <option value="always">Always keep</option>
              <option value="never">Always delete</option>
            </select>
          </label>
          <p className="settings-help settings-help-tight">
            What to do with the old game folder. You can choose differently for one title on its page.
          </p>

          <div className="settings-action">
            <div>
              <span>Find missing version numbers</span>
              <p className="settings-help settings-help-tight">
                For titles that show no version, VNCove looks for one in the game’s folder and files.
              </p>
            </div>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => void handleRescanVersions()}
              disabled={rescanningVersions}
            >
              {rescanningVersions ? 'Looking…' : 'Find versions'}
            </button>
          </div>
        </section>

        {isICloudSyncSupported() && <section className="settings-block" id="settings-spark-sync">
          <h2>Cloud save sync</h2>
          <p className="settings-help">
            Keeps Ren’Py saves the same on two computers. It only syncs when you press Sync in Save Manager or the sidebar. VNCove backs up any save it replaces, and asks you when it can’t tell which one is newer.
          </p>
          <label className="settings-check">
            <input
              type="checkbox"
              checked={cloudSyncEnabled}
              onChange={(e) => setCloudSyncEnabled(e.target.checked)}
            />
            <span>Enable cloud save sync</span>
          </label>
          {cloudSyncEnabled && (
            <>
              <div className="settings-field" style={{ marginTop: '12px' }}>
                <span>How to sync</span>
                <div className="settings-val-group">
                  <select
                    value={cloudSyncPlatform}
                    onChange={(e) =>
                      setCloudSyncPlatform(e.target.value as 'external_folder' | 'spark')
                    }
                    aria-label="Cloud sync method"
                  >
                    <option value="external_folder">
                      A folder you already sync
                    </option>
                    {isICloudSyncSupported() && (
                      <option value="spark">
                        Spark on iPhone or iPad (preview)
                      </option>
                    )}
                  </select>
                </div>
              </div>
              <div className="settings-field" style={{ marginTop: '12px' }}>
                <span>Sync folder</span>
                <div className="settings-val-group">
                  <span className="settings-dir-label">
                    {cloudSyncPath ||
                      (cloudSyncPlatform === 'spark'
                        ? 'Find Spark’s folder in iCloud Drive'
                        : 'No folder chosen yet')}
                  </span>
                  <button
                    type="button"
                    className="btn-secondary"
                    onClick={() => {
                      void safeInvoke<string | null>('pick_sync_folder')
                        .then((selected) => {
                          if (selected) {
                            setCloudSyncPath(selected);
                            showToast('Sync folder updated', 'success');
                          }
                        })
                        .catch(() => showToast('Could not open folder picker', 'error'));
                    }}
                  >
                    {cloudSyncPath ? 'Change…' : 'Choose…'}
                  </button>
                  {cloudSyncPath && (
                    <button
                      type="button"
                      className="btn-outline"
                      onClick={() => setCloudSyncPath('')}
                    >
                      Reset
                    </button>
                  )}
                </div>
              </div>
              <SyncFolderNote path={cloudSyncPath || null} />
              <p className="settings-help settings-help-tight" style={{ marginTop: '8px' }}>
                Check that this is the right folder before you sync. Changing how to sync clears it. Spark is a separate app, and syncing with it is still a preview.
              </p>
            </>
          )}
        </section>}

        <section className="settings-block" id="settings-renpy-sdk">
          <h2>Ren’Py engine versions</h2>
          <p className="settings-help">
            Some Ren’Py games are made for another system or won’t open by themselves. VNCove can often
            run them with its own copy of Ren’Py. Download the version closest to the game’s. If you
            already have the Ren’Py SDK, you can add it here, and VNCove makes its own copy.
          </p>

          <div className="settings-sdk-catalog">
            {catalog.map((entry) => {
              const busy = downloadingVersion === entry.version;
              const anyBusy = Boolean(downloadingVersion);
              return (
                <div
                  key={entry.version}
                  className={`settings-sdk-card settings-sdk-card--${entry.tier}${
                    entry.installed ? ' is-installed' : ''
                  }`}
                >
                  <div className="settings-sdk-card-main">
                    <div className="settings-sdk-card-head">
                      <strong>{entry.label}</strong>
                      <span className="settings-sdk-tier">{tierLabel(entry.tier)}</span>
                    </div>
                    <p className="settings-sdk-blurb">{entry.blurb}</p>
                    <p className="settings-sdk-meta">
                      ~{entry.approx_mb} MB · from renpy.org
                    </p>
                  </div>
                  <div className="settings-sdk-card-actions">
                    {entry.installed ? (
                      <>
                        <span className="settings-sdk-installed">Installed</span>
                        <button
                          type="button"
                          className="btn-outline"
                          disabled={anyBusy}
                          aria-label={`Remove ${entry.label}`}
                          onClick={() => void handleRemoveCatalogInstall(entry)}
                        >
                          Remove
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        className={entry.tier === 'current' ? 'btn-primary' : 'btn-secondary'}
                        disabled={anyBusy}
                        aria-label={busy ? `Downloading ${entry.label}` : `Download ${entry.label}`}
                        onClick={() => void handleDownloadSdk(entry.version)}
                      >
                        {busy ? 'Downloading…' : 'Download'}
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>

          {downloadProgress && (
            <div className="settings-sdk-progress" aria-live="polite">
              <div className="settings-sdk-progress-meta">
                <span>{downloadProgress.message}</span>
                {downloadProgress.pct != null && <span>{downloadProgress.pct}%</span>}
              </div>
              <div className="settings-sdk-progress-track">
                <div
                  className="settings-sdk-progress-fill"
                  style={{
                    width:
                      downloadProgress.pct != null ? `${downloadProgress.pct}%` : '35%',
                  }}
                />
              </div>
            </div>
          )}

          {sdks.length > 0 && (
            <>
              <h3 className="settings-subhead">Installed on {getPlatformName()}</h3>
              <ul className="settings-sdk-list">
                {sdks.map((s) => (
                  <li key={s.id}>
                    <div className="settings-sdk-main">
                      <strong>{s.label}</strong>
                      <span className="path-text">{s.path}</span>
                    </div>
                    <button
                      type="button"
                      className="btn-outline"
                      disabled={Boolean(downloadingVersion)}
                      aria-label={`Remove ${s.label}`}
                      onClick={() => void handleRemoveSdk(s)}
                    >
                      Remove
                    </button>
                  </li>
                ))}
              </ul>
            </>
          )}

          <button
            type="button"
            className="btn-secondary"
            disabled={Boolean(downloadingVersion)}
            onClick={() => void handleRegisterSdk()}
          >
            Add Ren’Py from a folder…
          </button>
          {sdkMsg && <p className="settings-help settings-help-tight">{sdkMsg}</p>}
        </section>

        <section className="settings-block">
          <h2>Setup tour</h2>
          <p className="settings-help">
            See the first steps again: spoilers, your library folder, and where saves are kept.
          </p>
          <button
            type="button"
            className="btn-secondary"
            onClick={() => useUiPrefsStore.getState().openSetupWizard()}
          >
            Relaunch Setup Tour
          </button>
        </section>

        <section className="settings-block">
          <h2>About</h2>
          <p className="settings-help">
            <strong>VNCove</strong> · {packageJson.version}
          </p>
          <p className="settings-help">
            See Help for privacy, network access and licenses. Each title’s page shows where its saves were found.
          </p>
          <p className="settings-help" style={{ marginTop: 10 }}>
            <strong>Protected game archives:</strong> Some creators lock their game’s files. VNCove respects that and doesn’t unlock them, so art, music, characters, routes and script length can’t be filled in for those games. Opening them, saves, playtime and your journal still work.
          </p>
        </section>
      </div>
        </div>

        <aside className="settings-side" aria-label="Library snapshot">
          <div className="settings-side-card">
            <h2>On {getPlatformName()}</h2>
            <ul className="settings-side-list">
              <li>
                <span>Titles</span>
                <strong>{titleCount}</strong>
              </li>
              <li>
                <span>Library folder</span>
                <strong title={libraryPath || undefined}>{libraryPath || 'Not set'}</strong>
              </li>
              <li>
                <span>Ren’Py versions</span>
                <strong>{sdks.length}</strong>
              </li>
              <li>
                <span>Auto checks</span>
                <strong>{autoCheckUpdates ? 'On' : 'Off'}</strong>
              </li>
              <li>
                <span>Last check</span>
                <strong>{lastCheckLabel || '—'}</strong>
              </li>
            </ul>
          </div>
        </aside>
      </div>
    </div>
  );
}
