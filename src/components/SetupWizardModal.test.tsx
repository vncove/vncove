import { describe, it, expect, beforeEach, vi, afterEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import { SetupWizardModal } from './SetupWizardModal';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import * as tauriHook from '../hooks/useTauri';
import { ToastHost } from './ToastHost';

describe('SetupWizardModal', () => {
  afterEach(() => vi.restoreAllMocks());
  beforeEach(() => {
    vi.spyOn(window.navigator, 'userAgent', 'get').mockReturnValue('Macintosh');
    useUiPrefsStore.setState({
      isSetupWizardOpen: false,
      spoilerAccess: useUiPrefsStore.getInitialState().spoilerAccess,
      hasCompletedSetup: false,
      cloudSyncEnabled: false,
      cloudSyncPlatform: 'external_folder',
      cloudSyncPath: '',
    });
  });

  it('renders nothing when isSetupWizardOpen is false', () => {
    const { container } = render(<SetupWizardModal />);
    expect(container).toBeEmptyDOMElement();
  });

  it('renders and advances through setup steps when open', () => {
    useUiPrefsStore.setState({ isSetupWizardOpen: true });
    render(<SetupWizardModal />);

    // Step 0: Welcome
    expect(screen.getByText('Welcome to VNCove')).toBeInTheDocument();
    expect(screen.getByText('Continue')).toBeInTheDocument();

    fireEvent.click(screen.getByText('Continue'));
    expect(screen.getByRole('heading', { name: 'Spoilers' })).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: /Balanced/ })).toBeChecked();
    expect(useUiPrefsStore.getState().spoilerAccess).toEqual({ covers: true, cast: true });
    fireEvent.click(screen.getByText('Strict'));
    expect(useUiPrefsStore.getState().spoilerAccess).toEqual({});
    fireEvent.click(screen.getByText('Light'));
    fireEvent.click(screen.getByText('Customize what appears'));
    expect(screen.getByLabelText('Cover art')).toBeChecked();
    expect(screen.getByLabelText('Characters and portraits')).toBeChecked();
    expect(screen.getByLabelText('Routes, endings and choices')).not.toBeChecked();
    fireEvent.click(screen.getByText('Off'));
    for (const box of screen.getAllByRole('checkbox')) expect(box).toBeChecked();
    fireEvent.click(screen.getByLabelText('Cover art'));
    expect(screen.getByText('Custom settings')).toBeInTheDocument();
    expect(useUiPrefsStore.getState().spoilerAccess.covers).toBe(false);

    // Library
    fireEvent.click(screen.getByText('Continue'));
    expect(screen.getByText('ZIP files and folders')).toBeInTheDocument();

    // Step 2: Save Locations Tutorial
    fireEvent.click(screen.getByText('Continue'));
    expect(screen.getByText('Where your saves are kept')).toBeInTheDocument();

    // Step 3: Cloud Save Sync (disabled by default)
    fireEvent.click(screen.getByText('Continue'));
    expect(screen.getByText('Cloud save sync')).toBeInTheDocument();
    const syncCheckbox = screen.getByLabelText(/Enable cloud save sync/i);
    expect(syncCheckbox).not.toBeChecked();
    expect(screen.queryByText('How to sync')).toBeNull();

    // Turning it on shows both ways to sync and location picker
    fireEvent.click(syncCheckbox);
    expect(syncCheckbox).toBeChecked();
    expect(screen.getByText('A folder you already sync')).toBeInTheDocument();
    expect(screen.getByText('Spark on iPhone or iPad (preview)')).toBeInTheDocument();
    expect(screen.getByText('Sync folder')).toBeInTheDocument();
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(null);
    fireEvent.click(screen.getByRole('button', { name: 'Choose…' }));
    expect(invoke.mock.calls).toEqual([['pick_sync_folder']]);

    // Step 4: Platform Features
    fireEvent.click(screen.getByText('Continue'));
    expect(screen.getByText('VNCove on macOS')).toBeInTheDocument();

    // Step 5: Ready
    fireEvent.click(screen.getByText('Continue'));
    expect(screen.getByText('Your library is ready')).toBeInTheDocument();

    // Finish
    fireEvent.click(screen.getByText('Open library'));
    expect(useUiPrefsStore.getState().hasCompletedSetup).toBe(true);
    expect(useUiPrefsStore.getState().isSetupWizardOpen).toBe(false);
  });

  it('lets a first-run user skip, and keeps setup complete with safe defaults', () => {
    useUiPrefsStore.setState({ isSetupWizardOpen: true });
    const onOpenLibrary = vi.fn();
    render(<><SetupWizardModal onOpenLibrary={onOpenLibrary} /><ToastHost /></>);
    expect(screen.queryByRole('button', { name: 'Exit tour' })).toBeNull();

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(useUiPrefsStore.getState().isSetupWizardOpen).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: 'Skip tour' }));
    const state = useUiPrefsStore.getState();
    expect(state.hasCompletedSetup).toBe(true);
    expect(state.isSetupWizardOpen).toBe(false);
    expect(state.cloudSyncEnabled).toBe(false);
    expect(JSON.parse(localStorage.getItem('vncove-ui-prefs')!).state.hasCompletedSetup).toBe(true);
    expect(onOpenLibrary).toHaveBeenCalled();
    expect(screen.getByText(/open the tour again from Settings/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  });

  it('offers returning users Exit tour instead of Skip tour', () => {
    useUiPrefsStore.setState({ isSetupWizardOpen: true, hasCompletedSetup: true });
    render(<SetupWizardModal />);
    expect(screen.getByRole('button', { name: 'Exit tour' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Skip tour' })).toBeNull();
  });
});
