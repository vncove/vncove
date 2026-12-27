import { SaveLocations } from './SaveLocations';
import { SpoilerPreferences } from '../components/Spoilers';
import { useState, useEffect, useRef } from 'react';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { useLibraryStore } from '../stores/libraryStore';
import { safeInvoke } from '../hooks/useTauri';
import {
  formatError,
  getOsName,
  isPlatformMac,
  isPlatformWindows,
  isPlatformLinux,
} from '../utils/paths';
import { useReportsStore } from '../stores/reportsStore';
import { showToast } from '../utils/toast';
import { WhatIsSent } from './WhatIsSent';
import {
  IconBooks,
  IconLock,
  IconGamepad,
  IconBook,
  IconFolder,
  IconLightbulb,
  IconSave,
  IconShieldCheck,
  IconSparkles,
  IconCloud,
  IconGlobe,
  IconZap,
  IconRefresh,
  IconTerminal,
  IconPackage,
  IconCheckCircle,
  IconEyeOff,
} from './Icons';
import './SetupWizardModal.css';

interface SetupWizardModalProps {
  onOpenImport?: () => void;
  onOpenLibrary?: () => void;
}

export function SetupWizardModal({ onOpenImport, onOpenLibrary }: SetupWizardModalProps) {
  const isOpen = useUiPrefsStore((s) => s.isSetupWizardOpen);
  const closeSetup = useUiPrefsStore((s) => s.closeSetupWizard);
  const setHasCompletedSetup = useUiPrefsStore((s) => s.setHasCompletedSetup);
  const cloudSyncEnabled = useUiPrefsStore((s) => s.cloudSyncEnabled);
  const setCloudSyncEnabled = useUiPrefsStore((s) => s.setCloudSyncEnabled);
  const cloudSyncPlatform = useUiPrefsStore((s) => s.cloudSyncPlatform);
  const setCloudSyncPlatform = useUiPrefsStore((s) => s.setCloudSyncPlatform);
  const cloudSyncPath = useUiPrefsStore((s) => s.cloudSyncPath);
  const setCloudSyncPath = useUiPrefsStore((s) => s.setCloudSyncPath);

  const libraryPath = useLibraryStore((s) => s.libraryPath);
  const setLibraryPath = useLibraryStore((s) => s.setLibraryPath);
  const fetchLibraryPath = useLibraryStore((s) => s.fetchLibraryPath);

  const [step, setStep] = useState(0);
  const [reports, setReports] = useState({ crash: false, usage: false });
  const savedReports = useRef(reports);
  const dialog = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const isMac = isPlatformMac();
  const steps = isMac ? [0, 1, 2, 3, 4, 5, 6] : [0, 1, 2, 3, 5, 6];
  const returning = useUiPrefsStore(s => s.hasCompletedSetup);
  const libraryError = useLibraryStore(s => s.error);
  useEffect(() => {
    if (!isOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (useUiPrefsStore.getState().isHelpModalOpen) return;
      if (event.key === 'Escape' && returning) {
        event.preventDefault();
        closeSetup();
        return;
      }
      if (event.key !== 'Tab' || !dialog.current) return;
      const nodes = dialog.current.querySelectorAll<HTMLElement>(
        'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
      );
      const list = Array.from(nodes).filter((n) => !n.hasAttribute('disabled'));
      if (list.length === 0) return;
      const first = list[0];
      const last = list[list.length - 1];
      if (!dialog.current.contains(document.activeElement)) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
      } else if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [closeSetup, isOpen, returning]);

  useEffect(() => {
    if (isOpen) {
      void fetchLibraryPath();
    } else {
      setStep(0);
    }
  }, [isOpen, fetchLibraryPath]);

  // Closing the tour must not drop focus to the page: go back to where it opened from.
  useEffect(() => {
    if (!isOpen) return;
    const opener = document.activeElement as HTMLElement | null;
    return () => {
      if (opener && opener !== document.body && opener.isConnected) return opener.focus();
      const heading = document.querySelector<HTMLElement>('main h1');
      if (!heading) return;
      heading.tabIndex = -1;
      heading.focus({ preventScroll: true });
    };
  }, [isOpen]);

  // Focus each step's heading: VoiceOver stays inside the dialog and reads the new step.
  useEffect(() => {
    const heading = isOpen ? body.current?.querySelector('h3') : null;
    if (!heading) return;
    heading.tabIndex = -1;
    heading.setAttribute('aria-describedby', 'setup-wizard-step');
    heading.focus({ preventScroll: true });
  }, [isOpen, step]);

  if (!isOpen) return null;

  const handlePickFolder = async () => {
    try {
      const selected = await safeInvoke<string | null>('pick_game_folder');
      if (selected) {
        await setLibraryPath(selected);
        const error = useLibraryStore.getState().error;
        if (error) showToast(error, 'error');
        else showToast('Library folder updated', 'success');
      }
    } catch {
      showToast('Could not open folder picker', 'error');
    }
  };

  const handlePickCloudSyncFolder = async () => {
    try {
      const selected = await safeInvoke<string | null>('pick_sync_folder');
      if (selected) {
        setCloudSyncPath(selected);
        showToast('Cloud sync folder updated', 'success');
      }
    } catch {
      showToast('Could not open folder picker', 'error');
    }
  };

  const handleFinish = (mode: 'none' | 'single' | 'batch' = 'none') => {
    setHasCompletedSetup(true);
    closeSetup();
    if (mode === 'single') {
      if (onOpenImport) {
        onOpenImport();
      } else {
        window.dispatchEvent(new CustomEvent('vncove-open-import'));
      }
    } else if (mode === 'batch') {
      window.dispatchEvent(new CustomEvent('vncove-open-batch-import'));
    } else {
      onOpenLibrary?.();
    }
  };

  /** Saved when the reader leaves the first step, and only if there is something to save. */
  const saveReports = () => {
    const { crash, usage } = savedReports.current;
    if (returning || (reports.crash === crash && reports.usage === usage)) return;
    savedReports.current = reports;
    useReportsStore.getState().choose(reports).catch((e) => showToast(formatError(e), 'error'));
  };

  const handleSkip = () => {
    if (step === 0) saveReports();
    handleFinish('none');
    showToast('Tour skipped. You can open the tour again from Settings, under Setup tour.', 'info');
  };

  const isWin = isPlatformWindows();
  const isLin = isPlatformLinux();
  const displayedLibrary = libraryPath || libraryError || 'Loading library folder…';

  return (
    <div ref={dialog} className="setup-wizard-overlay" role="dialog" aria-modal="true" aria-labelledby="setup-wizard-title">
      <div className="setup-wizard-modal">
        {/* Header */}
        <div className="setup-wizard-header">
          <div className="setup-wizard-title-group">
            <img src="/favicon.svg" alt="" className="setup-wizard-logo" />
            <h2 id="setup-wizard-title">VNCove setup</h2>
          </div>
          <span id="setup-wizard-step" className="sr-only">{`Step ${steps.indexOf(step) + 1} of ${steps.length}`}</span>
          <div className="setup-wizard-stepper" aria-hidden>
            {steps.map((i) => (
              <span
                key={i}
                className={`setup-wizard-dot ${
                  i === step ? 'is-active' : i < step ? 'is-completed' : ''
                }`}
              />
            ))}
          </div>
        </div>

        {/* Body Content */}
        <div className="setup-wizard-body" ref={body}>
          {/* STEP 0: Welcome */}
          {step === 0 && (
            <div className="setup-step">
              <div className="setup-step-hero">
                <div className="setup-step-icon" aria-hidden>
                  <IconBooks size={32} />
                </div>
                <h3>Welcome to VNCove</h3>
                <p className="setup-step-desc">
                  Keep your visual novels, saves and reading history in one library on your own computer.
                </p>
              </div>

              {!returning && (
                <fieldset className="setup-reports">
                  <legend>Help improve the beta</legend>
                  <p>Both are off unless you tick them. You can change them in Settings, under Privacy.</p>
                  <label className="settings-check">
                    <input type="checkbox" checked={reports.crash} onChange={(e) => setReports({ ...reports, crash: e.target.checked })} />
                    <span>Send crash reports</span>
                  </label>
                  <label className="settings-check">
                    <input type="checkbox" checked={reports.usage} onChange={(e) => setReports({ ...reports, usage: e.target.checked })} />
                    <span>Share anonymous usage counts</span>
                  </label>
                  <WhatIsSent />
                </fieldset>
              )}

              <div className="setup-feature-list">
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconLock size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>Local library, no account required</strong>
                    <p>VNDB lookups send titles or IDs. Update checks and SDK downloads use the internet. {isMac && 'Optional save sync uses a folder you choose.'} See Help for details.</p>
                  </div>
                </div>
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconGamepad size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>Plays more than Ren’Py</strong>
                    <p>Ren’Py games get the most: launching, saves, routes and art. You can also add Godot, Unity, RPG Maker, TyranoBuilder and KiriKiri games, and open them if they can run on this computer.</p>
                  </div>
                </div>
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconBook size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>Details from VNDB</strong>
                    <p>VNDB is a public database of visual novels. Link a game to it to get its synopsis, cover, characters and rating.</p>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* STEP 1: Library Location */}
          {step === 1 && (
            <div className="setup-step">
              <div className="setup-step-hero">
                <div className="setup-step-icon" aria-hidden>
                  <IconEyeOff size={32} />
                </div>
                <h3>Spoilers</h3>
              </div>
              <SpoilerPreferences />
            </div>
          )}

          {step === 2 && (
            <div className="setup-step">
              <div className="setup-step-hero">
                <div className="setup-step-icon" aria-hidden>
                  <IconFolder size={32} />
                </div>
                <h3>Where your games are kept</h3>
                <p className="setup-step-desc">
                  VNCove unzips games into this folder. It starts inside VNCove’s own data folder, and you can pick another folder or drive.
                </p>
              </div>

              <div className="setup-path-box">
                <strong>Library folder</strong>
                <div className="setup-path-display">
                  <span className="setup-path-val" title={displayedLibrary}>
                    {displayedLibrary}
                  </span>
                  <button type="button" className="btn-secondary" onClick={() => void handlePickFolder()}>
                    Change…
                  </button>
                </div>
              </div>

              <div className="setup-feature-list" style={{ marginTop: '16px' }}>
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconLightbulb size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>ZIP files and folders</strong>
                    <p>ZIP files are unzipped into your library folder. A game that’s already in a folder stays where it is, even on an external drive, unless you choose to copy it when you add it.</p>
                  </div>
                </div>
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconFolder size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>Changing it later</strong>
                    <p>You can change this in Settings. Games you’ve already added stay where they are.</p>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* STEP 2: Save locations */}
          {step === 3 && (
            <div className="setup-step">
              <div className="setup-step-hero">
                <div className="setup-step-icon" aria-hidden>
                  <IconSave size={32} />
                </div>
                <h3>Where your saves are kept</h3>
                <p className="setup-step-desc">
                  Games run in a sandbox unless you turn it off. In the sandbox, each game gets its own save folder inside VNCove. With it off, a game uses the usual folder on your computer, which other programs can open too.
                </p>
              </div>

              <SaveLocations />

              <div className="setup-feature-list" style={{ marginTop: '16px' }}>
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconRefresh size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>If you switch the sandbox on or off</strong>
                    <p>VNCove copies your saves to the new place. If a save is in both, it uses the newest and keeps the other as a backup. In Ren’Py games only save slots are copied. Gallery unlocks, seen text and preferences stay behind until you switch back.</p>
                  </div>
                </div>
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconSave size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>Save Manager</strong>
                    <p>Each game’s Saves page shows the saves VNCove found, and lets you back them up. Some games keep saves beside their own files, and VNCove looks there too.</p>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* STEP 3: Cloud Sync (opt-in, disabled by default) */}
          {step === 4 && (
            <div className="setup-step">
              <div className="setup-step-hero">
                <div className="setup-step-icon" aria-hidden>
                  <IconCloud size={32} />
                </div>
                <h3>Cloud save sync</h3>
                <p className="setup-step-desc">
                  Keep Ren’Py saves the same on two computers. It’s off by default, and it only syncs when you press Sync in Save Manager or the sidebar.
                </p>
              </div>

              <div className="setup-path-box">
                <label className="settings-check" style={{ margin: 0 }}>
                  <input
                    type="checkbox"
                    checked={cloudSyncEnabled}
                    onChange={(e) => setCloudSyncEnabled(e.target.checked)}
                  />
                  <span>
                    <strong>Enable cloud save sync</strong>
                  </span>
                </label>
              </div>

              {cloudSyncEnabled ? (
                <>
                  <div className="setup-path-box" style={{ marginTop: '12px' }}>
                    <strong>How to sync</strong>
                    <div className="setup-feature-list" style={{ marginTop: '8px' }}>
                      <label
                        className="setup-feature-card"
                        style={{
                          cursor: 'pointer',
                          borderColor:
                            cloudSyncPlatform === 'external_folder' ? 'var(--accent)' : undefined,
                        }}
                      >
                        <input
                          type="radio"
                          name="setup-cloud-platform"
                          checked={cloudSyncPlatform === 'external_folder'}
                          onChange={() => setCloudSyncPlatform('external_folder')}
                          style={{ marginTop: '3px' }}
                        />
                        <div className="setup-feature-info">
                          <strong>A folder you already sync</strong>
                          <p>Any folder in iCloud Drive, Dropbox, OneDrive or Syncthing, or on an external drive.</p>
                        </div>
                      </label>
                      {!isLin && (
                        <label
                          className="setup-feature-card"
                          style={{
                            cursor: 'pointer',
                            borderColor: cloudSyncPlatform === 'spark' ? 'var(--accent)' : undefined,
                          }}
                        >
                          <input
                            type="radio"
                            name="setup-cloud-platform"
                            checked={cloudSyncPlatform === 'spark'}
                            onChange={() => setCloudSyncPlatform('spark')}
                            style={{ marginTop: '3px' }}
                          />
                          <div className="setup-feature-info">
                            <strong>Spark on iPhone or iPad (preview)</strong>
                            <p>Syncs with Spark’s folder in iCloud Drive. We haven’t tested it all the way to an iPhone and back yet.</p>
                          </div>
                        </label>
                      )}
                    </div>
                  </div>

                  <div className="setup-path-box" style={{ marginTop: '12px' }}>
                    <strong>Sync folder</strong>
                    <div className="setup-path-display">
                      <span
                        className="setup-path-val"
                        title={cloudSyncPath || undefined}
                      >
                        {cloudSyncPath || (cloudSyncPlatform === 'spark'
                          ? 'Find Spark’s folder in iCloud Drive'
                          : 'No folder chosen yet')}
                      </span>
                      <button
                        type="button"
                        className="btn-secondary"
                        onClick={() => void handlePickCloudSyncFolder()}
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
                </>
              ) : (
                <div className="setup-feature-list" style={{ marginTop: '16px' }}>
                  <div className="setup-feature-card">
                    <span className="setup-feature-icon" aria-hidden>
                      <IconLock size={18} />
                    </span>
                    <div className="setup-feature-info">
                      <strong>Your saves stay on this computer</strong>
                      <p>You can turn sync on later in Settings, under Cloud save sync.</p>
                    </div>
                  </div>
                </div>
              )}
            </div>
          )}

          {/* STEP 4: Platform Features */}
          {step === 5 && (
            <div className="setup-step">
              <div className="setup-step-hero">
                <div className="setup-step-icon" aria-hidden>
                  <IconSparkles size={32} />
                </div>
                <h3>VNCove on {getOsName()}</h3>
                <p className="setup-step-desc">
                  What’s different on this system.
                </p>
              </div>

              <div className="setup-feature-list">
                {isMac && (
                  <>
                    <div className="setup-feature-card">
                      <span className="setup-feature-icon" aria-hidden>
                        <IconGlobe size={18} />
                      </span>
                      <div className="setup-feature-info">
                        <strong>Translation on your Mac</strong>
                        <p>Translate Ren’Py games that come with separate .rpy script files, on device with macOS 15 or later and Xcode Command Line Tools.</p>
                      </div>
                    </div>
                  </>
                )}

                {isWin && (
                  <>
                    <div className="setup-feature-card">
                      <span className="setup-feature-icon" aria-hidden>
                        <IconZap size={18} />
                      </span>
                      <div className="setup-feature-info">
                        <strong>Windows games</strong>
                        <p>Windows builds open directly, usually with nothing else to install. What else VNCove offers depends on the game’s engine.</p>
                      </div>
                    </div>
                    <div className="setup-feature-card">
                      <span className="setup-feature-icon" aria-hidden>
                        <IconRefresh size={18} />
                      </span>
                      <div className="setup-feature-info">
                        <strong>Mac builds of Ren’Py games</strong>
                        <p>If a Ren’Py game only comes as a Mac app, VNCove can try running it with a matching Ren’Py version from Settings.</p>
                      </div>
                    </div>
                  </>
                )}

                {isLin && (
                  <>
                    <div className="setup-feature-card">
                      <span className="setup-feature-icon" aria-hidden>
                        <IconTerminal size={18} />
                      </span>
                      <div className="setup-feature-info">
                        <strong>Linux launch options</strong>
                        <p>Launch compatible Linux builds or, with the sandbox off, try Wine for Windows builds.</p>
                      </div>
                    </div>
                    <div className="setup-feature-card">
                      <span className="setup-feature-icon" aria-hidden>
                        <IconPackage size={18} />
                      </span>
                      <div className="setup-feature-info">
                        <strong>Sandboxed games</strong>
                        <p>Games run in a sandbox that needs the Bubblewrap package. Where X11 is in use, also on most Wayland desktops, a harmful game could still get out through other programs’ windows. Wine games can’t be sandboxed.</p>
                      </div>
                    </div>
                  </>
                )}
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconShieldCheck size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>First-launch check</strong>
                    <p>VNCove asks before a game’s first launch, and again if its files change. Open only games you trust.</p>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* STEP 5: Ready to Read */}
          {step === 6 && (
            <div className="setup-step">
              <div className="setup-step-hero">
                <div className="setup-step-icon" aria-hidden>
                  <IconCheckCircle size={32} />
                </div>
                <h3>Your library is ready</h3>
                <p className="setup-step-desc">
                  Add your first game now, or look around first.
                </p>
              </div>

              <div className="setup-feature-list">
                <div className="setup-feature-card">
                  <span className="setup-feature-icon" aria-hidden>
                    <IconLightbulb size={18} />
                  </span>
                  <div className="setup-feature-info">
                    <strong>See this again</strong>
                    <p>Open this tour again from Settings, under Setup tour.</p>
                  </div>
                </div>
              </div>
            </div>
          )}
        </div>

        {/* Footer Navigation */}
        <div className={`setup-wizard-footer${step === 6 ? ' is-final' : ''}`}>
          <div className="setup-wizard-footer-left">
            {returning ? (
              <button type="button" className="btn-outline" onClick={closeSetup}>Exit tour</button>
            ) : step < 6 && (
              <button type="button" className="btn-outline" onClick={handleSkip}>Skip tour</button>
            )}
            {step > 0 && (
              <button
                type="button"
                className="btn-outline"
                onClick={() => setStep(steps[steps.indexOf(step) - 1])}
              >
                Back
              </button>
            )}
          </div>

          <div className="setup-wizard-footer-right">
            {step < 6 ? (
              <button
                type="button"
                className="btn-primary"
                onClick={() => {
                  if (step === 0) saveReports();
                  setStep(steps[steps.indexOf(step) + 1]);
                }}
              >
                Continue
              </button>
            ) : (
              <>
                <button
                  type="button"
                  className="btn-outline"
                  onClick={() => handleFinish('none')}
                >
                  Open library
                </button>
                <button
                  type="button"
                  className="btn-outline"
                  onClick={() => handleFinish('batch')}
                >
                  Add several titles
                </button>
                <button
                  type="button"
                  className="btn-primary"
                  onClick={() => handleFinish('single')}
                >
                  {returning ? 'Add title' : 'Add first title'}
                </button>
              </>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
