import { SaveLocations } from './SaveLocations';
import { useState, useEffect, useLayoutEffect, useRef } from 'react';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { useReportsStore } from '../stores/reportsStore';
import { getOsName, isPlatformMac, isPlatformWindows } from '../utils/paths';
import packageJson from '../../package.json';
import { REPOSITORY, WEBSITE } from '../utils/problemReport';
import { IconX, IconExternalLink } from './Icons';
import './AppHelpModal.css';

type HelpTab = 'info' | 'saves' | 'shortcuts' | 'links';

export function AppHelpModal() {
  const isOpen = useUiPrefsStore((s) => s.isHelpModalOpen);
  const closeHelp = useUiPrefsStore((s) => s.closeHelpModal);
  const openSetup = useUiPrefsStore((s) => s.openSetupWizard);

  const [activeTab, setActiveTab] = useState<HelpTab>('info');
  const [notices, setNotices] = useState('');

  const panel = useRef<HTMLDialogElement>(null);

  useLayoutEffect(() => {
    if (!isOpen || !panel.current) return;
    const opener = document.activeElement;
    const dialog = panel.current;
    dialog.showModal();
    const controls = () => Array.from(dialog.querySelectorAll<HTMLElement>(
      'button:enabled, a[href], summary, [tabindex="0"]'
    )).filter(node => !node.closest('details:not([open])') || node.matches('summary'));
    controls()[0]?.focus();

    // Help may sit above an import dialog or the setup tour.
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopImmediatePropagation();
        closeHelp();
      } else if (e.key === 'Tab') {
        e.stopImmediatePropagation();
        const items = controls();
        const first = items[0];
        const last = items[items.length - 1];
        if (!dialog.contains(document.activeElement) ||
            document.activeElement === (e.shiftKey ? first : last)) {
          e.preventDefault();
          (e.shiftKey ? last : first)?.focus();
        }
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('keydown', onKey, true);
      dialog.close();
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, [isOpen, closeHelp]);

  // Listen for global custom event 'vncove-open-help'
  useEffect(() => {
    const handleOpen = () => useUiPrefsStore.getState().openHelpModal();
    window.addEventListener('vncove-open-help', handleOpen);
    return () => window.removeEventListener('vncove-open-help', handleOpen);
  }, []);

  if (!isOpen) return null;

  const isMac = isPlatformMac();
  const cmdKey = isMac ? '⌘' : 'Ctrl';

  return (
    <dialog ref={panel} className="app-help-overlay" onCancel={closeHelp} aria-modal="true" aria-labelledby="app-help-title">
      <div className="app-help-modal">
        {/* Header */}
        <div className="app-help-head">
          <div className="app-help-brand">
            <img src="/favicon.svg" alt="" className="app-help-logo" />
            <div>
              <h2 id="app-help-title">VNCove Help</h2>
              <span>v{packageJson.version} · {getOsName()}</span>
            </div>
          </div>
          <button
            type="button"
            className="close-btn"
            onClick={closeHelp}
            aria-label="Close help"
          >
            <IconX size={16} />
          </button>
        </div>

        {/* Tab Navigation */}
        <div className="app-help-tabs">
          <button
            type="button"
            className={`app-help-tab ${activeTab === 'info' ? 'is-active' : ''}`}
            aria-pressed={activeTab === 'info'}
            onClick={() => setActiveTab('info')}
          >
            About
          </button>
          <button
            type="button"
            className={`app-help-tab ${activeTab === 'saves' ? 'is-active' : ''}`}
            aria-pressed={activeTab === 'saves'}
            onClick={() => setActiveTab('saves')}
          >
            Saves
          </button>
          <button
            type="button"
            className={`app-help-tab ${activeTab === 'shortcuts' ? 'is-active' : ''}`}
            aria-pressed={activeTab === 'shortcuts'}
            onClick={() => setActiveTab('shortcuts')}
          >
            Shortcuts
          </button>
          <button
            type="button"
            className={`app-help-tab ${activeTab === 'links' ? 'is-active' : ''}`}
            aria-pressed={activeTab === 'links'}
            onClick={() => setActiveTab('links')}
          >
            Links
          </button>
        </div>

        {/* Body Content */}
        <div className="app-help-body">
          {/* TAB: About */}
          {activeTab === 'info' && (
            <div className="app-help-section">
              <div className="app-help-info-card">
                <h4>About VNCove</h4>
                <p>
                  A library, launcher and save manager for visual novels. Your library is kept on this computer.
                </p>
              </div>

              <div className="app-help-info-card">
                <h4>Which games work</h4>
                <p>
                  VNCove opens games and finds their saves for Ren’Py, Godot and Unity. For RPG Maker it finds saves in the usual folders. It can open KiriKiri and TyranoBuilder games too, but it doesn’t find their saves.
                </p>
              </div>

              <div className="app-help-info-card">
                <h4>Game updates</h4>
                <p>
                  On a game’s page, open Game settings and add its itch.io project page or GitHub
                  page under Sources. Then choose Check library for updates in Library to see what’s
                  new. VNCove can also check by itself if you turn that on in the app’s Settings.
                </p>
              </div>

              <div className="app-help-info-card">
                <h4>Privacy and security</h4>
                <p>
                  Your library is stored locally. VNDB searches and matching send queries, and batch
                  import matches on VNDB unless you untick it; linked titles can request metadata, covers and characters by ID. Update checks contact
                  configured sites, including itch.io and GitHub. Game downloads contact itch.io, and
                  SDK downloads contact renpy.org.
                  {isMac && ' Optional save sync copies Ren’Py saves to a selected folder or Spark on iCloud Drive (preview).'} Games
                  can’t connect to the network unless you allow it for a title or turn its sandbox off. On a Mac,
                  a game can still open a web page in your browser, which could send information out. Only
                  launch software you trust. Crash reports and usage counts are sent only if you turn them on
                  in Settings, under Privacy.
                  {isPlatformWindows() && ' This window uses Microsoft Edge WebView2, which includes Microsoft Defender SmartScreen and collects and sends information to Microsoft as described in the Microsoft Privacy Statement.'}
                </p>
              </div>

              <div className="app-help-info-card">
                <h4>Credits and licenses</h4>
                <p>Built with Tauri and React. Fonts by the Figtree and Fraunces projects. Metadata from VNDB (vndb.org), under the Open Database License, where linked. Games and media belong to their respective rights holders. No endorsement implied.</p>
                {import.meta.env.PROD && (
                  <details onToggle={async (event) => {
                    if (!event.currentTarget.open || notices) return;
                    try {
                      const response = await fetch('/THIRD-PARTY-NOTICES.txt');
                      if (!response.ok) throw new Error();
                      setNotices(await response.text());
                    } catch {
                      setNotices('Unable to read the bundled notices.');
                    }
                  }}>
                    <summary>Licenses and source information</summary>
                    <pre style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', maxHeight: '20rem', overflow: 'auto' }}>{notices || 'Loading…'}</pre>
                  </details>
                )}
              </div>
            </div>
          )}

          {/* TAB: Saves */}
          {activeTab === 'saves' && (
            <div className="app-help-section">
              <div className="app-help-info-card">
                <h4>Finding and backing up saves</h4>
                <p>
                  Open a game’s Saves page to see the saves VNCove found. If you’ve just saved in the game, choose Refresh. Before a big choice, choose Back up to keep a copy you can go back to.
                </p>
              </div>

              {isMac && (
                <div className="app-help-info-card">
                  <h4>Cloud save sync</h4>
                  <p>
                    Turn it on in Settings, under Cloud save sync. In Compare &amp; sync, check that the folder is right. Sync all keeps the newer save and backs up the one it replaces. If two different saves have the same time, you choose which to keep. Syncing with Spark on iPhone and iPad is a preview and is still being tested.
                  </p>
                </div>
              )}

              <details>
                <summary className="btn-outline" style={{ width: '100%', marginTop: '8px', cursor: 'pointer', display: 'list-item' }}>
                  Save file locations
                </summary>
                <SaveLocations />
              </details>
            </div>
          )}

          {/* TAB: Shortcuts */}
          {activeTab === 'shortcuts' && (
            <div className="app-help-section">
              <div className="app-help-shortcuts-grid">
                <div className="app-help-shortcut-row">
                  <span>Add title</span>
                  <kbd className="app-help-kbd">{cmdKey} + O</kbd>
                </div>
                <div className="app-help-shortcut-row">
                  <span>Search the library</span>
                  <kbd className="app-help-kbd">{cmdKey} + F</kbd>
                </div>
                <div className="app-help-shortcut-row">
                  <span>Open Settings</span>
                  <kbd className="app-help-kbd">{cmdKey} + ,</kbd>
                </div>
                <div className="app-help-shortcut-row">
                  <span>Open Help</span>
                  <kbd className="app-help-kbd">?</kbd>
                </div>
                <div className="app-help-shortcut-row">
                  <span>Show covers or list</span>
                  <kbd className="app-help-kbd">{cmdKey} + 1 / {cmdKey} + 2</kbd>
                </div>
                <div className="app-help-shortcut-row">
                  <span>Open the selected title</span>
                  <kbd className="app-help-kbd">Space</kbd>
                </div>
                <div className="app-help-shortcut-row">
                  <span>Close Help, or a setup tour you reopened</span>
                  <kbd className="app-help-kbd">Esc</kbd>
                </div>
                {isMac && <>
                <div className="app-help-shortcut-row">
                  <span>Close the window</span>
                  <kbd className="app-help-kbd">{cmdKey} + W</kbd>
                </div>
                <div className="app-help-shortcut-row">
                  <span>Quit VNCove</span>
                  <kbd className="app-help-kbd">{cmdKey} + Q</kbd>
                </div>
                </>}
              </div>
            </div>
          )}

          {/* TAB: Links */}
          {activeTab === 'links' && (
            <div className="app-help-section">
              <div className="app-help-links-list">
                <a
                  href={WEBSITE}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="app-help-link-item"
                >
                  <span>VNCove website</span>
                  <IconExternalLink size={14} />
                </a>
                <a
                  href={`${WEBSITE}docs/`}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="app-help-link-item"
                >
                  <span>User guides</span>
                  <IconExternalLink size={14} />
                </a>
                <a
                  href={`${REPOSITORY}/releases`}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="app-help-link-item"
                >
                  <span>Downloads and release notes</span>
                  <IconExternalLink size={14} />
                </a>
                <a
                  href={REPOSITORY}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="app-help-link-item"
                >
                  <span>VNCove on GitHub</span>
                  <IconExternalLink size={14} />
                </a>
                <button
                  type="button"
                  className="app-help-link-item"
                  onClick={() => {
                    closeHelp();
                    void useReportsStore.getState().openProblem();
                  }}
                >
                  <span>Report a problem…</span>
                </button>
                <a
                  href="https://vndb.org"
                  target="_blank"
                  rel="noopener noreferrer"
                  className="app-help-link-item"
                >
                  <span>The Visual Novel Database (VNDB)</span>
                  <IconExternalLink size={14} />
                </a>
                <a
                  href="https://apps.apple.com/app/spark-renpy-novels/id6474479684"
                  target="_blank"
                  rel="noopener noreferrer"
                  className="app-help-link-item"
                >
                  <span>Spark: Ren’Py Novels for iOS</span>
                  <IconExternalLink size={14} />
                </a>
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="app-help-foot">
          <button
            type="button"
            className="btn-outline"
            onClick={() => {
              closeHelp();
              openSetup();
            }}
          >
            Relaunch Setup Tour
          </button>
        </div>
      </div>
    </dialog>
  );
}
