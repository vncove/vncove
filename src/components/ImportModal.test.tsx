import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import * as tauriHook from '../hooks/useTauri';
import { CommitImportRequest, Game, SourcePreview } from '../types';
import { ImportModal } from './ImportModal';

const samplePreview: SourcePreview = {
  source_path: '/tmp/my_game_v1.zip',
  is_zip: true,
  engine: 'renpy',
  title: 'My Game Archive',
  version: '1.0',
  query_titles: ['My Game Archive', 'MyGame'],
  developer: null,
};

const sampleGame: Game = {
  id: 'g1',
  title: 'Imported Game',
  path: '/library/my_game',
  engine: 'renpy',
  cover_image: null,
  vndb_id: null,
  status: 'unread',
  dev_status: 'in_development',
  rating: null,
  notes: null,
  date_added: '2026-01-01T00:00:00Z',
  last_played: null,
  play_time_secs: 0,
  version: '1.0',
  itch_url: null,
  patreon_url: null,
  vndb_rating: null,
  vndb_description: null,
  developer: null,
  publishers: null,
  vndb_length: null,
  vndb_relations: null,
  sandboxed: true,
  managed_install: true,
  block_network: false,
  pinned_runtime: null,
  override_annoyances: false,
  a11y_tts: false,
  a11y_fonts: false,
  a11y_translate: false,
  auto_extract_art: false,
  auto_extract_music: false,
  last_update_check_at: null,
  tweaks: null,
  keep_old_versions: 'ask',
  route_tracking_mode: null,
  length_override_minutes: null,
  script_length_minutes: null,
  script_word_count: null,
  progress_offset_minutes: null,
  route_spoiler_policy: null,
  tags: [],
};

describe('ImportModal', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('shows a single Choose folder or ZIP button on the source step', () => {
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(null as never);

    render(<ImportModal isOpen onClose={() => {}} onComplete={() => {}} />);

    const chooseBtn = screen.getByRole('button', { name: 'Choose folder or ZIP…' });
    expect(chooseBtn).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Choose folder…/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Choose zip…/i })).not.toBeInTheDocument();

    fireEvent.click(chooseBtn);
    expect(invoke).toHaveBeenCalledWith('pick_game_source');
  });

  it.each([false, true])('waits for consent before sending titles to VNDB (duplicate: %s)', async (duplicate) => {
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (command: string) => {
      if (command === 'analyze_source') return samplePreview;
      if (command === 'find_import_matches') return duplicate ? [{ game: sampleGame, match_kind: 'duplicate' }] : [];
      if (command === 'suggest_vndb_for_queries') return { extracted_title: 'My Game Archive', query_titles: samplePreview.query_titles, candidates: [], auto_linked_id: null };
    }) as typeof tauriHook.safeInvoke);

    render(<ImportModal isOpen initialSourcePath={samplePreview.source_path} onClose={() => {}} onComplete={() => {}} />);
    if (duplicate) fireEvent.click(await screen.findByRole('button', { name: /different game/ }));

    const vndbChoice = await screen.findByRole('button', { name: /Find it on VNDB/ });
    expect(vndbChoice).toHaveTextContent(/vndb\.org/i);
    expect(invoke.mock.calls.filter(([command]) => command.includes('vndb'))).toHaveLength(0);

    fireEvent.click(vndbChoice);
    expect(invoke).toHaveBeenCalledWith('suggest_vndb_for_queries', { queries: samplePreview.query_titles });
    expect(await screen.findByText(/No matches found on VNDB/)).toBeInTheDocument();
  });

  it.each([false, true])('passes on that the reader called it a different game (%s)', async (isAnother) => {
    let request: CommitImportRequest | undefined;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (command: string, args?: Record<string, any>) => {
      if (command === 'analyze_source') return samplePreview;
      if (command === 'find_import_matches') return isAnother ? [{ game: sampleGame, match_kind: 'title' }] : [];
      if (command === 'commit_import') request = args?.request;
      return sampleGame;
    }) as typeof tauriHook.safeInvoke);
    render(<ImportModal isOpen initialSourcePath={samplePreview.source_path} onClose={() => {}} onComplete={() => {}} />);
    if (isAnother) fireEvent.click(await screen.findByRole('button', { name: /different game/ }));
    fireEvent.click(await screen.findByRole('button', { name: /Fill in the details myself/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Next' }));
    await waitFor(() => expect(request?.is_another_game).toBe(isAnother));
  });

  it('says VNDB could not be reached instead of reporting no matches', async () => {
    const unreachable = 'VNDB couldn’t be reached. Check your connection and try again.';
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (command: string) => {
      if (command === 'analyze_source') return samplePreview;
      if (command === 'find_import_matches') return [];
      if (command.includes('vndb')) throw unreachable;
    }) as typeof tauriHook.safeInvoke);

    render(<ImportModal isOpen initialSourcePath={samplePreview.source_path} onClose={() => {}} onComplete={() => {}} />);
    fireEvent.click(await screen.findByRole('button', { name: /Find it on VNDB/ }));
    expect(await screen.findByText(new RegExp(unreachable))).toBeInTheDocument();
    expect(screen.queryByText(/No matches found on VNDB/)).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Search' }));
    expect(await screen.findByText(new RegExp(unreachable))).toBeInTheDocument();
    expect(screen.queryByText(/No matches found on VNDB/)).not.toBeInTheDocument();
  });

  it('lets the user adjust the detected name before searching VNDB', async () => {
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (command: string) => {
      if (command === 'analyze_source') return samplePreview;
      if (command === 'find_import_matches') return [];
      if (command === 'suggest_vndb_for_queries') {
        return {
          extracted_title: 'Corrected Title',
          query_titles: ['Corrected Title'],
          candidates: [
            {
              id: 'v9000042',
              title: 'Corrected Title Official',
              score: 0.94,
              developer: 'Studio VN',
              description: null,
              image_url: 'https://t.vndb.org/cv/9000042.jpg',
              dev_status_label: 'Finished',
              matched_query: 'Corrected Title',
            },
          ],
          auto_linked_id: 'v9000042',
        };
      }
    }) as typeof tauriHook.safeInvoke);

    render(<ImportModal isOpen initialSourcePath={samplePreview.source_path} onClose={() => {}} onComplete={() => {}} />);

    const detectedInput = await screen.findByLabelText('Title');
    expect(detectedInput).toHaveValue('My Game Archive');
    fireEvent.change(detectedInput, { target: { value: 'Corrected Title' } });

    fireEvent.click(screen.getByRole('button', { name: /Find it on VNDB/ }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('suggest_vndb_for_queries', {
        queries: ['Corrected Title', 'My Game Archive', 'MyGame'],
      });
    });

    expect(await screen.findByText('Best match')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Search VNDB' })).toHaveValue('Corrected Title');
  });

  it('lets the user attach a VNDB ID manually when no matches are found', async () => {
    let submitted: CommitImportRequest | undefined;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'analyze_source') return samplePreview;
      if (cmd === 'find_import_matches') return [];
      if (cmd === 'suggest_vndb_for_queries') {
        return { extracted_title: 'My Game Archive', query_titles: [], candidates: [], auto_linked_id: null };
      }
      if (cmd === 'search_vndb') {
        return [
          {
            id: 'v999999',
            title: 'Tideline',
            description: null,
            rating: 8.4,
            image_url: null,
            tags: [],
            developer: 'Lantern Works',
            dev_status_label: 'Finished',
          },
        ];
      }
      if (cmd === 'commit_import') {
        submitted = args?.request as CommitImportRequest;
        return { ...sampleGame, title: submitted.title, vndb_id: submitted.vndb_id };
      }
      return undefined;
    }) as typeof tauriHook.safeInvoke);

    render(<ImportModal isOpen initialSourcePath={samplePreview.source_path} onClose={() => {}} onComplete={() => {}} />);

    fireEvent.click(await screen.findByRole('button', { name: /Find it on VNDB/ }));
    const idInput = await screen.findByRole('textbox', { name: 'VNDB ID' });
    fireEvent.change(idInput, { target: { value: 'https://vndb.org/v999999' } });
    fireEvent.click(screen.getByRole('button', { name: 'Use this ID' }));

    expect(await screen.findByRole('button', { name: /Tideline/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Next' }));

    await waitFor(() => {
      expect(submitted).toBeDefined();
    });
    expect(submitted?.vndb_id).toBe('v999999');
    expect(submitted?.title).toBe('Tideline');
    // Nobody chose one, so the import doesn't claim one.
    expect(submitted?.dev_status).toBe('unknown');
  });

  it('opens after first rendering closed, as the Library mounts it', () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(undefined as never);
    const props = { onClose: () => {}, onComplete: () => {} };

    // The Library keeps the dialog mounted and flips `isOpen`. A hook declared after the
    // closed early return used to change the hook count here and crash the whole app.
    const view = render(<ImportModal isOpen={false} {...props} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    view.rerender(<ImportModal isOpen {...props} />);
    expect(screen.getByRole('dialog', { name: 'Add title' })).toBeInTheDocument();

    view.rerender(<ImportModal isOpen={false} {...props} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('gives accessible names to the Paste path and VNDB search inputs', async () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((cmd: string) => {
      if (cmd === 'analyze_source') {
        return Promise.resolve({
          source_path: '/games/MyVN',
          is_zip: false,
          title: 'My Visual Novel',
          version: '1.0',
          developer: 'Studio',
          engine: 'renpy',
          query_titles: ['My Visual Novel'],
        } as never);
      }
      if (cmd === 'find_import_matches') {
        return Promise.resolve([] as never);
      }
      if (cmd === 'suggest_vndb_for_queries') {
        return Promise.resolve({ extracted_title: 'My Visual Novel', query_titles: [], candidates: [], auto_linked_id: null } as never);
      }
      return Promise.resolve(undefined as never);
    });

    render(<ImportModal isOpen onClose={() => {}} onComplete={() => {}} />);

    fireEvent.click(screen.getByRole('button', { name: 'Paste a path…' }));
    const pasteInput = screen.getByRole('textbox', { name: 'Full path to the folder or ZIP file' });
    expect(pasteInput).toBeInTheDocument();

    fireEvent.change(pasteInput, { target: { value: '/games/MyVN' } });
    fireEvent.click(screen.getByRole('button', { name: 'Next' }));

    fireEvent.click(await screen.findByRole('button', { name: /Find it on VNDB/ }));
    const vndbInput = await screen.findByRole('textbox', { name: 'Search VNDB' });
    expect(vndbInput).toBeInTheDocument();
  });

  it('keeps a title typed on the Details step and submits it to commit_import', async () => {
    let submitted: CommitImportRequest | undefined;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'analyze_source') return samplePreview;
      if (cmd === 'find_import_matches') return [];
      if (cmd === 'commit_import') {
        submitted = args?.request as CommitImportRequest;
        return { ...sampleGame, title: submitted.title };
      }
      return undefined;
    }) as typeof tauriHook.safeInvoke);

    render(
      <ImportModal
        isOpen
        initialSourcePath={samplePreview.source_path}
        onClose={() => {}}
        onComplete={() => {}}
      />
    );

    const manualBtn = await screen.findByRole('button', { name: /Fill in the details myself/ });
    fireEvent.click(manualBtn);

    const titleInput = await screen.findByLabelText('Title');
    expect(titleInput).toHaveValue('My Game Archive');

    fireEvent.change(titleInput, { target: { value: 'My Custom Title' } });
    expect(titleInput).toHaveValue('My Custom Title');

    fireEvent.click(screen.getByRole('button', { name: 'Next' }));

    await waitFor(() => {
      expect(submitted).toBeDefined();
    });
    expect(submitted?.title).toBe('My Custom Title');
  });

  it('keeps a title picked from VNDB search and submits it to commit_import', async () => {
    let submitted: CommitImportRequest | undefined;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'analyze_source') return samplePreview;
      if (cmd === 'find_import_matches') return [];
      if (cmd === 'suggest_vndb_for_queries') return { extracted_title: 'My Game Archive', query_titles: [], candidates: [], auto_linked_id: null };
      if (cmd === 'search_vndb') {
        return [{ id: 'v9001234', title: 'VNDB Official Title', description: null, rating: null, image_url: null, tags: [] }];
      }
      if (cmd === 'commit_import') {
        submitted = args?.request as CommitImportRequest;
        return { ...sampleGame, title: submitted.title, vndb_id: submitted.vndb_id };
      }
      return undefined;
    }) as typeof tauriHook.safeInvoke);

    render(
      <ImportModal
        isOpen
        initialSourcePath={samplePreview.source_path}
        onClose={() => {}}
        onComplete={() => {}}
      />
    );

    fireEvent.click(await screen.findByRole('button', { name: /Find it on VNDB/ }));
    const searchBtn = await screen.findByRole('button', { name: 'Search' });
    fireEvent.click(searchBtn);

    const vndbOption = await screen.findByRole('button', { name: /VNDB Official Title/ });
    fireEvent.click(vndbOption);

    fireEvent.click(screen.getByRole('button', { name: 'Next' }));

    await waitFor(() => {
      expect(submitted).toBeDefined();
    });
    expect(submitted?.title).toBe('VNDB Official Title');
    expect(submitted?.vndb_id).toBe('v9001234');
  });

  it('goes back to what the game says when the reader drops a VNDB match', async () => {
    let submitted: CommitImportRequest | undefined;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'analyze_source') return { ...samplePreview, developer: 'Paper Studio' };
      if (cmd === 'find_import_matches') return [];
      if (cmd === 'suggest_vndb_for_queries') {
        const match = (id: string, title: string, developer: string | null) =>
          ({ id, title, developer, score: 0.95, image_url: null, matched_query: null });
        return {
          extracted_title: 'My Game Archive',
          query_titles: [],
          candidates: [match('v9001', 'Lantern Song', 'Lantern Works'), match('v9002', 'Lantern Song 2', null)],
          auto_linked_id: 'v9001',
        };
      }
      if (cmd === 'commit_import') {
        submitted = args?.request as CommitImportRequest;
        return sampleGame;
      }
      return undefined;
    }) as typeof tauriHook.safeInvoke);
    render(
      <ImportModal isOpen initialSourcePath={samplePreview.source_path} onClose={() => {}} onComplete={() => {}} />
    );

    // The best match is selected without a click.
    fireEvent.click(await screen.findByRole('button', { name: /Find it on VNDB/ }));
    expect(await screen.findByRole('button', { name: /Best match/ })).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: /Lantern Song 2/ }));
    fireEvent.click(screen.getByRole('button', { name: 'Fill in myself' }));
    expect(await screen.findByLabelText('Title')).toHaveValue('My Game Archive');
    expect(screen.getByLabelText('Developer')).toHaveValue('Paper Studio');

    // A title that the reader typed is kept, also after another match.
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    fireEvent.click(screen.getByRole('button', { name: /Best match/ }));
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'My own title' } });
    fireEvent.click(screen.getByRole('button', { name: /Fill in the details myself/ }));
    expect(await screen.findByLabelText('Title')).toHaveValue('My own title');
    expect(screen.getByLabelText('Developer')).toHaveValue('Paper Studio');

    fireEvent.click(screen.getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(submitted).toBeDefined());
    expect(submitted).toMatchObject({ title: 'My own title', developer: 'Paper Studio', vndb_id: null });
  });

  it('sends an empty title when untouched so the backend uses the discovered metadata title', async () => {
    let submitted: CommitImportRequest | undefined;
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'analyze_source') return samplePreview;
      if (cmd === 'find_import_matches') return [];
      if (cmd === 'commit_import') {
        submitted = args?.request as CommitImportRequest;
        return { ...sampleGame, title: 'Discovered Metadata Title' };
      }
      return undefined;
    }) as typeof tauriHook.safeInvoke);

    render(
      <ImportModal
        isOpen
        initialSourcePath={samplePreview.source_path}
        onClose={() => {}}
        onComplete={() => {}}
      />
    );

    const manualBtn = await screen.findByRole('button', { name: /Fill in the details myself/ });
    fireEvent.click(manualBtn);

    const titleInput = await screen.findByLabelText('Title');
    expect(titleInput).toHaveValue('My Game Archive');

    fireEvent.click(screen.getByRole('button', { name: 'Next' }));

    await waitFor(() => {
      expect(submitted).toBeDefined();
    });
    expect(submitted?.title).toBe('');
  });

  it('shows a clear ZIP files error for unsupported archive extensions', async () => {
    render(<ImportModal isOpen onClose={() => {}} onComplete={() => {}} />);

    fireEvent.click(screen.getByRole('button', { name: 'Paste a path…' }));
    fireEvent.change(screen.getByRole('textbox', { name: 'Full path to the folder or ZIP file' }), {
      target: { value: '/games/archive.rar' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Next' }));

    expect(
      await screen.findByText('Only ZIP files are supported. Extract the archive first, then add the folder.')
    ).toBeInTheDocument();
  });

  it('renders calm demo upgrade copy without duplicate secondary buttons', async () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation((async (cmd: string) => {
      if (cmd === 'analyze_source') return samplePreview;
      if (cmd === 'find_import_matches') {
        return [{ game: sampleGame, match_kind: 'demo_upgrade', reason: 'Demo installed' }];
      }
      return undefined;
    }) as typeof tauriHook.safeInvoke);

    render(
      <ImportModal
        isOpen
        initialSourcePath={samplePreview.source_path}
        onClose={() => {}}
        onComplete={() => {}}
      />
    );

    const hint = await screen.findByText(/You already have the demo of this game\./);
    expect(hint.textContent).not.toContain('!');
    expect(screen.getByRole('button', { name: 'Replace demo and keep saves' })).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: /Keep both, without copying saves/i })).toHaveLength(1);
  });
});
