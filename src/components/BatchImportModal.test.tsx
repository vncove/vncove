import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import * as tauriHook from '../hooks/useTauri';
import {
  BatchImportRequest,
  BatchImportSummary,
  BatchScanCandidate,
  BatchScanSummary,
} from '../types';
import { BatchImportModal } from './BatchImportModal';

const sampleCandidates: BatchScanCandidate[] = [
  {
    id: '/vns/alpha',
    source_path: '/vns/Alpha',
    relative_path: 'Reading/Alpha',
    is_zip: false,
    title: 'Alpha Story',
    version: '1.0',
    engine: 'renpy',
    query_titles: ['Alpha Story'],
    confidence: 'high',
    status: 'new',
    matched_game_id: null,
    matched_game_title: null,
    match_reason: null,
    duplicate_in_batch: false,
    selected_by_default: true,
  },
  {
    id: '/vns/beta.zip',
    source_path: '/vns/Beta.zip',
    relative_path: 'Beta.zip',
    is_zip: true,
    title: 'Beta Archive',
    version: '2.1',
    engine: 'rpgmaker',
    query_titles: ['Beta Archive'],
    confidence: 'high',
    status: 'new',
    matched_game_id: null,
    matched_game_title: null,
    match_reason: null,
    duplicate_in_batch: false,
    selected_by_default: true,
  },
  {
    id: '/vns/existing',
    source_path: '/vns/Existing',
    relative_path: 'Existing',
    is_zip: false,
    title: 'Already Here',
    version: '1.0',
    engine: 'renpy',
    query_titles: ['Already Here'],
    confidence: 'high',
    status: 'already_installed',
    matched_game_id: 'g-existing',
    matched_game_title: 'Already Here',
    match_reason: 'Same folder is already in your library',
    duplicate_in_batch: false,
    selected_by_default: false,
  },
  {
    id: '/vns/updated',
    source_path: '/vns/Updated',
    relative_path: 'Updated',
    is_zip: false,
    title: 'Growing Tale',
    version: '2.0',
    engine: 'renpy',
    query_titles: ['Growing Tale'],
    confidence: 'high',
    status: 'update',
    matched_game_id: 'g-grow',
    matched_game_title: 'Growing Tale',
    match_reason: "Update for 'Growing Tale' (installed v1.0 → v2.0)",
    duplicate_in_batch: false,
    selected_by_default: false,
  },
];

describe('BatchImportModal', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(false);
  });

  it('scans initialPaths, defaults to new high-confidence titles, and commits with inline title edits', async () => {
    let capturedReq: BatchImportRequest | null = null;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd, args) => {
      if (cmd === 'scan_batch_sources') {
        const res: BatchScanSummary = {
          scanId: String(args?.scanId || 'scan-1'),
          candidates: sampleCandidates,
          unsupportedArchives: ['/vns/Unsupported.rar'],
          scannedDirs: 12,
          cancelled: false,
        };
        return res;
      }
      if (cmd === 'commit_batch_import') {
        capturedReq = args?.request as BatchImportRequest;
        const summary: BatchImportSummary = {
          importedGames: [],
          failures: [],
          cancelled: false,
          vndbEnrichmentStarted: true,
        };
        return summary;
      }
      return null;
    });

    const onClose = vi.fn();
    const onComplete = vi.fn();

    render(
      <BatchImportModal
        isOpen
        initialPaths={['/vns']}
        onClose={onClose}
        onComplete={onComplete}
      />
    );

    // Wait for scan to finish and review table to render
    await waitFor(() => {
      expect(screen.getByDisplayValue('Alpha Story')).toBeInTheDocument();
    });

    // Unsupported archive banner is visible
    expect(screen.getByText(/Skipped 1 unsupported archive/i)).toBeInTheDocument();

    // Filter tabs reflect counts
    expect(screen.getByRole('tab', { name: /All \(4\)/ })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /New \(2\)/ })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /Updates \(1\)/ })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /In library \(1\)/ })).toBeInTheDocument();

    // Only the 2 new high-confidence titles are selected by default
    const importBtn = screen.getByRole('button', { name: /Add 2 titles/i });
    expect(importBtn).not.toBeDisabled();

    // Inline edit title
    const alphaInput = screen.getByDisplayValue('Alpha Story');
    fireEvent.change(alphaInput, { target: { value: 'Alpha Story (Edited)' } });

    fireEvent.click(importBtn);

    await waitFor(() => {
      expect(onComplete).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    });

    expect(capturedReq).not.toBeNull();
    expect(capturedReq!.items).toHaveLength(2);
    expect(capturedReq!.items[0].title).toBe('Alpha Story (Edited)');
    expect(capturedReq!.copy_folders).toBe(false);
    expect(capturedReq!.sandboxed).toBe(true);
    expect(capturedReq!.auto_match_vndb).toBe(false);
  });

  it('shows failure summary and retries failed items', async () => {
    let commitAttempts = 0;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd, args) => {
      if (cmd === 'scan_batch_sources') {
        return {
          scanId: String(args?.scanId || 'scan-2'),
          candidates: sampleCandidates.slice(0, 2),
          unsupportedArchives: [],
          scannedDirs: 2,
          cancelled: false,
        } satisfies BatchScanSummary;
      }
      if (cmd === 'commit_batch_import') {
        commitAttempts++;
        if (commitAttempts === 1) {
          return {
            importedGames: [],
            failures: [
              {
                sourcePath: '/vns/Beta.zip',
                title: 'Beta Archive',
                error: 'Invalid or corrupt zip',
              },
            ],
            cancelled: false,
            vndbEnrichmentStarted: false,
          } satisfies BatchImportSummary;
        }
        return {
          importedGames: [],
          failures: [],
          cancelled: false,
          vndbEnrichmentStarted: false,
        } satisfies BatchImportSummary;
      }
      return null;
    });

    const onClose = vi.fn();
    const onComplete = vi.fn();

    render(
      <BatchImportModal
        isOpen
        initialPaths={['/vns']}
        onClose={onClose}
        onComplete={onComplete}
      />
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /Add 2 titles/i })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole('button', { name: /Add 2 titles/i }));

    // Stays open on summary when a failure occurs
    await waitFor(() => {
      expect(screen.getByText(/Invalid or corrupt zip/i)).toBeInTheDocument();
    });
    expect(onClose).not.toHaveBeenCalled();

    // Retry failed item
    fireEvent.click(screen.getByRole('button', { name: /Retry 1 failed/i }));

    await waitFor(() => {
      expect(commitAttempts).toBe(2);
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('shows "Scan stopped." when the user cancels a scan before results are found', async () => {
    let finishScan!: (value: BatchScanSummary) => void;
    const pendingScan = new Promise<BatchScanSummary>((resolve) => {
      finishScan = resolve;
    });

    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd, args) => {
      if (cmd === 'scan_batch_sources') return pendingScan;
      if (cmd === 'cancel_batch_scan') {
        finishScan({
          scanId: String(args?.scanId || 'scan-cancel'),
          candidates: [],
          unsupportedArchives: [],
          scannedDirs: 3,
          cancelled: true,
        });
        return null;
      }
      return null;
    });

    render(
      <BatchImportModal
        isOpen
        initialPaths={['/vns']}
        onClose={() => {}}
        onComplete={() => {}}
      />
    );

    const stopBtn = await screen.findByRole('button', { name: 'Stop scan' });
    fireEvent.click(stopBtn);

    expect(await screen.findByText('Scan stopped.')).toBeInTheDocument();
    expect(
      screen.queryByText('No games or ZIP files were found in that folder.')
    ).not.toBeInTheDocument();
  });

  it('marks a ZIP with a password, which can’t be chosen', async () => {
    const reason = 'This ZIP has a password. Extract it yourself and choose the folder instead.';
    let request: BatchImportRequest | undefined;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd, args) => {
      if (cmd === 'scan_batch_sources') {
        const locked = { ...sampleCandidates[0], id: '/vns/paper boat.zip', title: 'Paper Boat', is_zip: true, status: 'locked' as const, match_reason: reason, selected_by_default: false };
        return { scanId: String(args?.scanId), candidates: [sampleCandidates[0], locked], unsupportedArchives: [], scannedDirs: 1, cancelled: false } as any;
      }
      if (cmd === 'commit_batch_import') {
        request = args?.request as BatchImportRequest;
        return { importedGames: [], failures: [], cancelled: false, vndbEnrichmentStarted: false } as any;
      }
      return null;
    });
    render(<BatchImportModal isOpen initialPaths={['/vns']} onClose={() => {}} onComplete={() => {}} />);
    const box = await screen.findByRole('checkbox', { name: 'Select Paper Boat' });
    expect(box).toBeDisabled();
    expect(box).toHaveAccessibleDescription(reason);
    expect(screen.getByText('Has a password')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'All (2)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'New (1)' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Select visible' }));
    fireEvent.click(screen.getByRole('button', { name: 'Add 1 title' }));
    await waitFor(() => expect(request?.items.map((item) => item.title)).toEqual([sampleCandidates[0].title]));
  });

  it.each([true, false])('adds a game to a title with only saves if the reader agrees (%s)', async (agrees) => {
    let request: BatchImportRequest | undefined;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd, args) => {
      if (cmd === 'scan_batch_sources') {
        const candidates = sampleCandidates.slice(0, 1).map((c) => ({ ...c, joins: { id: 'saves', title: 'Paper Boat' } }));
        return { scanId: String(args?.scanId), candidates, unsupportedArchives: [], scannedDirs: 1, cancelled: false } as any;
      }
      if (cmd === 'commit_batch_import') {
        request = args?.request as BatchImportRequest;
        return { importedGames: [], failures: [], cancelled: false, vndbEnrichmentStarted: false } as any;
      }
      return null;
    });
    render(<BatchImportModal isOpen initialPaths={['/vns']} onClose={() => {}} onComplete={() => {}} />);
    const join = await screen.findByRole('checkbox', { name: /Add it to “Paper Boat”/ });
    expect(join).toBeChecked();
    if (!agrees) fireEvent.click(join);
    fireEvent.click(screen.getByRole('button', { name: /^(Add|Import) 1/ }));
    await waitFor(() => expect(request?.items[0].join_game_id).toBe(agrees ? 'saves' : null));
  });
});
