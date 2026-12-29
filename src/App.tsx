import { useEffect } from 'react';
import { filesKeptMessage, showToast } from './utils/toast';
import { Routes, Route, useNavigate, useLocation } from 'react-router-dom';
import { Sidebar } from './components/Sidebar';
import { Library } from './pages/Library';
import { GameDetail } from './pages/GameDetail';
import { SaveManager } from './pages/SaveManager';
import { TranslateWorkflow } from './pages/TranslateWorkflow';
import { ArtShelf } from './pages/ArtShelf';
import { MusicShelf } from './pages/MusicShelf';
import { Settings } from './pages/Settings';
import { Journal } from './pages/Journal';
import { ToastHost } from './components/ToastHost';
import { LaunchOverlay } from './components/LaunchOverlay';
import { CollectionEditorModal } from './components/CollectionEditorModal';
import { SetupWizardModal } from './components/SetupWizardModal';
import { AppHelpModal } from './components/AppHelpModal';
import { ReportProblemDialog } from './components/ReportProblemDialog';
import { useReportsStore } from './stores/reportsStore';
import { featureOf } from './utils/interfaceErrors';
import { applyTheme, useThemeStore } from './stores/themeStore';
import { applyUiScale, useUiPrefsStore } from './stores/uiPrefsStore';
import { useLibraryStore } from './stores/libraryStore';
import type { Game } from './types';
import { useAutoUpdateChecks } from './hooks/useAutoUpdateChecks';
import { useRouteFocus } from './hooks/useRouteFocus';
import { isTauri, safeInvoke } from './hooks/useTauri';
import './App.css';

function useAppShortcuts() {
  const navigate = useNavigate();
  const location = useLocation();

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      const tag = t?.tagName?.toLowerCase();
      const inField =
        tag === 'input' ||
        tag === 'textarea' ||
        tag === 'select' ||
        Boolean(t?.isContentEditable);

      // Plain ? or F1 (when not typing in a field) → help modal
      if (!inField && (e.key === '?' || e.key === 'F1')) {
        e.preventDefault();
        useUiPrefsStore.getState().openHelpModal();
        return;
      }

      const mod = e.metaKey || e.ctrlKey;
      if (!mod) return;

      // Mod+1 → grid view, Mod+2 → list view
      if (e.key === '1') {
        if (inField) return;
        e.preventDefault();
        useUiPrefsStore.getState().setViewMode('grid');
        return;
      }
      if (e.key === '2') {
        if (inField) return;
        e.preventDefault();
        useUiPrefsStore.getState().setViewMode('list');
        return;
      }

      // Mod+, → settings (skip when typing in a field)
      if (e.key === ',') {
        if (inField) return;
        e.preventDefault();
        navigate('/settings');
        return;
      }

      // Mod+O → add / import visual novel
      if (e.key === 'o' || e.key === 'O') {
        if (inField) return;
        e.preventDefault();
        window.dispatchEvent(new CustomEvent('vncove-open-import'));
        return;
      }

      // Mod+? or Mod+/ → help
      if (e.key === '?' || e.key === '/') {
        if (inField) return;
        e.preventDefault();
        useUiPrefsStore.getState().openHelpModal();
        return;
      }

      // Mod+F → focus library search (allowed even from other inputs)
      if (e.key === 'f' || e.key === 'F') {
        e.preventDefault();
        const focusSearch = () => {
          document.getElementById('shelf-search')?.focus();
        };
        if (location.pathname !== '/') {
          navigate('/');
          window.requestAnimationFrame(() => {
            window.requestAnimationFrame(focusSearch);
          });
        } else {
          focusSearch();
        }
      }
    };

    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [navigate, location.pathname]);
}

function App() {
  const themeId = useThemeStore((s) => s.activeThemeId);
  const uiScale = useUiPrefsStore((s) => s.uiScale);

  useEffect(() => {
    applyTheme(themeId);
    applyUiScale(uiScale);
  }, [themeId, uiScale]);

  useEffect(() => {
    let unlistenHelp: (() => void) | undefined;
    let unlistenTour: (() => void) | undefined;
    let unlistenImport: (() => void) | undefined;
    let unlistenProblem: (() => void) | undefined;
    let cancelled = false;
    let unlistenWarning: (() => void) | undefined;
    let unlistenKept: (() => void) | undefined;
    let unlistenNote: (() => void) | undefined;
    let unlistenCover: (() => void) | undefined;

    if (isTauri()) {
      import('@tauri-apps/api/event').then(({ listen }) => {
        listen<string>('vncove-import-warning', ({ payload }) => {
          if (!cancelled) showToast(payload, 'error', { stays: true });
        }).then((un) => {
          if (cancelled) un();
          else unlistenWarning = un;
        });
        listen<string>('vncove-import-note', ({ payload }) => {
          if (!cancelled) showToast(payload, 'info', { stays: true });
        }).then((un) => {
          if (cancelled) un();
          else unlistenNote = un;
        });
        listen<Game>('vncove-cover-arrived', ({ payload }) => {
          if (!cancelled) useLibraryStore.getState().showCover(payload);
        }).then((un) => {
          if (cancelled) un();
          else unlistenCover = un;
        });
        listen<number>('vncove-files-kept', ({ payload }) => {
          if (!cancelled) showToast(filesKeptMessage(payload), 'info', { stays: true });
        }).then((un) => {
          if (cancelled) un();
          else unlistenKept = un;
        });
        listen('vncove-open-help', () => {
          useUiPrefsStore.getState().openHelpModal();
        }).then((un) => {
          unlistenHelp = un;
        });
        listen('vncove-open-tour', () => {
          useUiPrefsStore.getState().openSetupWizard();
        }).then((un) => {
          unlistenTour = un;
        });
        listen('vncove-report-problem', () => {
          void useReportsStore.getState().openProblem();
        }).then((un) => {
          unlistenProblem = un;
        });
        listen('vncove-open-import', () => {
          window.dispatchEvent(new CustomEvent('vncove-open-import'));
        }).then((un) => {
          unlistenImport = un;
        });
      });
    }

    return () => {
      cancelled = true;
      unlistenWarning?.();
      unlistenKept?.();
      unlistenNote?.();
      unlistenCover?.();
      unlistenHelp?.();
      unlistenTour?.();
      unlistenImport?.();
      unlistenProblem?.();
    };
  }, []);

  const { pathname } = useLocation();
  const navigate = useNavigate();
  useEffect(() => {
    const single = () => navigate('/', { state: { importMode: 'single' } });
    const batch = () => navigate('/', { state: { importMode: 'batch' } });
    window.addEventListener('vncove-open-import', single);
    window.addEventListener('vncove-open-batch-import', batch);
    return () => {
      window.removeEventListener('vncove-open-import', single);
      window.removeEventListener('vncove-open-batch-import', batch);
    };
  }, [navigate]);
  useEffect(() => {
    const feature = featureOf(pathname);
    if (feature && isTauri()) void safeInvoke('count_feature', { feature }).catch(() => {});
  }, [pathname]);
  // The first setup comes before any question.
  const isSetUp = useUiPrefsStore((s) => s.hasCompletedSetup);
  useEffect(() => {
    if (isSetUp) void useReportsStore.getState().askAboutClose();
  }, [isSetUp]);
  useAppShortcuts();
  useAutoUpdateChecks();
  useRouteFocus();

  return (
    <div className="app-container">
      <Sidebar />
      <main className="main-content">
        {/* A different title must never inherit temporary reveals from the previous page. */}
        <Routes key={pathname}>
          <Route path="/" element={<Library />} />
          <Route path="/game/:id" element={<GameDetail />} />
          <Route path="/game/:id/saves" element={<SaveManager />} />
          <Route path="/game/:id/translate" element={<TranslateWorkflow />} />
          <Route path="/game/:id/art" element={<ArtShelf />} />
          <Route path="/game/:id/music" element={<MusicShelf />} />
          <Route path="/journal" element={<Journal />} />
          <Route path="/settings" element={<Settings />} />
        </Routes>
      </main>
      <ToastHost />
      <LaunchOverlay />
      <CollectionEditorModal />
      <SetupWizardModal onOpenLibrary={() => navigate('/')} />
      <AppHelpModal />
      <ReportProblemDialog />
    </div>
  );
}

export default App;
