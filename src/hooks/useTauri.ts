import { invoke } from '@tauri-apps/api/core';
import { DEFAULT_ENGINE_ORDER, ENGINE_LABELS, capsForEngine } from '../utils/engine';

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export async function safeInvoke<T>(command: string, args?: Record<string, any>): Promise<T> {
  if (isTauri()) {
    try {
      return await invoke(command, args);
    } catch (error) {
      console.error(`Tauri invoke error on ${command}:`, error);
      throw error;
    }
  }
  
  // Mock implementations for non-Tauri environment
  if (import.meta.env.DEV) {
    console.log(`Mock invoke: ${command}`, args);
  }
  
  if (command === 'get_all_games') {
    const { MOCK_GAMES } = await import('../data/mockData');
    return MOCK_GAMES as unknown as T;
  }
  if (command === 'get_game') {
    const { MOCK_GAMES } = await import('../data/mockData');
    const game = MOCK_GAMES.find(g => g.id === args?.id);
    if (!game) throw new Error('Game not found');
    return game as unknown as T;
  }
  if (command === 'get_saves') {
    const { MOCK_SAVES, MOCK_SAVES_LISTING, MOCK_GAMES } = await import('../data/mockData');
    const gameId = args?.gameId ?? args?.game_id;
    const game = MOCK_GAMES.find((g) => g.id === gameId);
    const engine = game?.engine ?? 'other';
    const slots = MOCK_SAVES.filter((s) => s.game_id === gameId);
    return {
      ...MOCK_SAVES_LISTING,
      engine,
      capabilities: capsForEngine(engine),
      slots,
      save_location: slots.length > 0 ? MOCK_SAVES_LISTING.save_location : null,
    } as unknown as T;
  }
  if (command === 'get_cores_catalog') {
    return DEFAULT_ENGINE_ORDER.map((id) => ({
      id,
      label: ENGINE_LABELS[id],
      capabilities: capsForEngine(id),
    })) as unknown as T;
  }
  if (command === 'update_game') {
    const { MOCK_GAMES } = await import('../data/mockData');
    const patch = args?.game || {};
    const existing = MOCK_GAMES.find(g => g.id === patch.id);
    return { ...(existing || {}), ...patch } as unknown as T;
  }
  if (command === 'analyze_source') {
    const path = args?.path || 'game';
    const title = path.split('/').pop()?.replace(/\.zip$/i, '') || 'Game';
    // Prefer renpy for zip/app-ish paths in browser mocks (matches real detect often enough)
    const lower = path.toLowerCase();
    let engine = 'renpy';
    if (lower.includes('unity')) engine = 'unity';
    else if (lower.includes('rpg')) engine = 'rpgmaker';
    return {
      source_path: path,
      is_zip: /\.zip$/i.test(path),
      engine,
      title: title.replace(/[-_]+/g, ' '),
      version: '0.1',
      query_titles: [title],
      developer: null,
    } as unknown as T;
  }
  if (command === 'suggest_vndb_for_queries') {
    return {
      extracted_title: (args?.queries as string[])?.[0] || '',
      query_titles: args?.queries || [],
      candidates: [],
      auto_linked_id: null,
    } as unknown as T;
  }
  if (command === 'commit_import' || command === 'update_install') {
    const path = args?.request?.source_path || 'imported';
    const raw = path.split('/').pop() || 'New Game';
    const title = raw
      .replace(/[-_+.]+/g, ' ')
      .replace(/([a-z])([A-Z])/g, '$1 $2')
      .replace(/\s+/g, ' ')
      .trim()
      .replace(/^\w/, (c: string) => c.toUpperCase()) || 'New Game';
    return {
      id: `mock-${Date.now()}`,
      title,
      engine: 'renpy' as const,
      path,
      cover_image: null,
      vndb_id: null,
      status: 'unread' as const,
      dev_status: args?.request?.dev_status ?? 'unknown',
      rating: null,
      notes: null,
      date_added: new Date().toISOString(),
      last_played: null,
      play_time_secs: 0,
      version: '0.1',
      itch_url: null,
      patreon_url: null,
      last_update_check_at: null,
      vndb_rating: null,
      vndb_description: null,
      developer: null,
      publishers: null,
      vndb_length: null,
      vndb_relations: null,
      sandboxed: Boolean(args?.request?.options?.sandboxed),
      managed_install: false,
      block_network: true,
      pinned_runtime: null,
      override_annoyances: false,
      a11y_tts: false,
      a11y_fonts: false,
      a11y_translate: false,
      auto_extract_art: false,
      auto_extract_music: false,
      tags: [],
    } as unknown as T;
  }
  if (command === 'suited_renpy_sdk') return { version: null, path: null, in_catalog: false } as T;
  if (command === 'list_renpy_sdks' || command === 'get_pending_updates' || command === 'get_game_updates' || command === 'list_game_links' || command === 'extract_text_units') {
    return [] as unknown as T;
  }
  // Art appears once it has been "extracted", so the empty state can be seen too.
  if (command === 'art_duplicate_groups') return [] as T;
  if (command === 'list_game_art' || command === 'extract_game_art') {
    const g = globalThis as { __shelfMockArt?: Set<string> };
    const extracted = (g.__shelfMockArt ??= new Set<string>());
    const gameId = String(args?.gameId ?? '');
    if (command === 'extract_game_art') extracted.add(gameId);
    if (!extracted.has(gameId) || gameId !== '1') return [] as unknown as T;
    const { MOCK_ART } = await import('../data/mockData');
    return MOCK_ART.map((a) => ({ ...a })) as unknown as T;
  }
  if (command === 'list_renpy_sdk_catalog') {
    return [
      {
        version: '8.5.3',
        label: "Ren’Py 8.5.3 · Current",
        blurb: 'Latest stable Ren’Py 8.',
        tier: 'current',
        approx_mb: 140,
        download_url: 'https://www.renpy.org/dl/8.5.3/renpy-8.5.3-sdk.zip',
        installed: false,
        installed_id: null,
        installed_path: null,
      },
    ] as unknown as T;
  }
  if (command === 'get_reading_tools_status') {
    return {
      fonts_active: false,
      translation_active: false,
      translation_lang: null,
      translation_lines: 0,
      translation_has_pack: false,
      detected_engine_version: null,
      project_root: null,
    } as unknown as T;
  }
  if (command === 'read_string_map_file') {
    return {} as unknown as T;
  }
  if (command === 'apple_translate_available') {
    return false as unknown as T;
  }
  if (command === 'run_apple_translate_batch') {
    const texts = (args?.request as { texts?: string[] } | undefined)?.texts || [];
    return texts.map((t) => `[mock] ${t}`) as unknown as T;
  }
  if (command === 'get_sandbox_info') {
    return { sandboxed: false, path: null, size_bytes: 0, block_network: false } as unknown as T;
  }
  if (command === 'get_reports' || command === 'choose_reports' || command === 'delete_report_data') {
    // The browser build has nothing to send with.
    const { crash = false, usage = false } = (args ?? {}) as { crash?: boolean; usage?: boolean };
    return { crash, usage, waiting: [], sent: [], contacted: false, deletion_waiting: false, sends: false } as unknown as T;
  }
  if (command === 'get_launch_protection') {
    // The browser build launches nothing, so it has nothing to claim.
    return null as unknown as T;
  }
  if (command === 'get_private_copy') {
    return null as unknown as T;
  }
  if (command === 'reset_private_copy') {
    return undefined as unknown as T;
  }
  if (command === 'audit_game_security') {
    return {
      severity: 'nothing_found',
      signature: 'unsigned',
      anomalies: [],
      anomaly_count: 0,
      scanned_files_count: 42,
    } as unknown as T;
  }
  if (command === 'toggle_game_sandbox') {
    const { MOCK_GAMES } = await import('../data/mockData');
    return { ...MOCK_GAMES[0], sandboxed: Boolean(args?.enabled) } as unknown as T;
  }
  if (command === 'reveal_sandbox_folder') {
    return undefined as unknown as T;
  }
  if (command === 'check_game_updates') {
    return {
      game_id: args?.gameId,
      source: 'itch.io',
      current_version: null,
      remote_version: null,
      remote_url: null,
      has_update: false,
      message: 'Mock: no update',
    } as unknown as T;
  }
  if (command === 'check_all_game_updates') {
    return { checked: 0, found: 0, errors: 0, results: [] } as unknown as T;
  }
  if (command === 'dismiss_game_update' || command === 'delete_game_link') {
    return undefined as unknown as T;
  }
  if (command === 'adopt_all_remote_versions') {
    return (args?.items?.length || 0) as unknown as T;
  }
  if (command === 'rescan_missing_versions') {
    return { scanned: 0, updated: 0, games: [] } as unknown as T;
  }
  if (command === 'add_game_link' || command === 'update_game_link') {
    const req = args?.request || {};
    return {
      id: req.id || `link-${Date.now()}`,
      game_id: req.game_id,
      provider: req.provider || 'custom',
      url: req.url || '',
      label: req.label ?? null,
      role: req.role || 'release',
      check_mode: req.check_mode || 'html_scrape',
      extra_json: req.extra_json ?? null,
      is_primary_update: Boolean(req.is_primary_update),
    } as unknown as T;
  }
  if (command === 'game_has_protected_archives') {
    return false as unknown as T;
  }
  if (['pick_game_source', 'pick_game_folder', 'pick_sync_folder', 'pick_library_folder', 'pick_renpy_sdk_folder', 'pick_file', 'pick_export_file'].includes(command)) {
    return null as unknown as T;
  }
  if (command === 'pick_batch_zips') {
    return [] as unknown as T;
  }
  if (command === 'search_vndb') {
    return [] as unknown as T;
  }
  if (command === 'suggest_vndb_match') {
    const title = (args?.gameId as string) || 'Untitled';
    return {
      extracted_title: title,
      query_titles: [],
      candidates: [],
      auto_linked_id: null,
    } as unknown as T;
  }
  if (command === 'link_vndb') {
    return safeInvoke('get_game', { id: args?.gameId });
  }
  if (command === 'launch_game') {
    if (import.meta.env.DEV) {
      console.log('Mock launch', args);
    }
    return {
      pid: 12345,
      program: 'mock',
      confirmed: true,
      soft_confirm: false,
      message: 'Mock: title is running',
    } as unknown as T;
  }
  if (command === 'find_import_matches') {
    return [] as unknown as T;
  }
  if (command === 'title_is_running' || command === 'title_appears_ready') {
    return false as unknown as T;
  }
  if (
    command === 'delete_game' ||
    command === 'register_renpy_sdk' ||
    command === 'remove_renpy_sdk' ||
    command === 'download_renpy_sdk' ||
    command === 'export_game_progress' ||
    command === 'import_game_progress' ||
    command === 'apply_fonts' ||
    command === 'disable_fonts' ||
    command === 'apply_translation' ||
    command === 'disable_translation' ||
    command === 're_enable_translation' ||
    command === 'end_play_session_cmd'
  ) {
    if (import.meta.env.DEV) {
      console.log('Mock', command, args);
    }
    return undefined as unknown as T;
  }
  if (command === 'backup_save' || command === 'restore_save') {
    return null as unknown as T;
  }
  if (command === 'get_library_path') {
    return '~/Library/Application Support/com.vncove.desktop/library' as unknown as T;
  }
  // In-memory collections for browser / mock mode
  if (typeof (globalThis as any).__shelfCollections === 'undefined') {
    (globalThis as any).__shelfCollections = [] as Array<{
      id: string;
      name: string;
      position: number;
      created_at: string;
      game_ids: string[];
    }>;
  }
  const mockCollections = () =>
    (globalThis as any).__shelfCollections as Array<{
      id: string;
      name: string;
      position: number;
      created_at: string;
      game_ids: string[];
    }>;

  if (command === 'detect_spark_sync_status') {
    return {
      icloud_detected: true,
      detected_path: '~/Library/Mobile Documents/com~apple~CloudDocs/Spark/Echoes of the Stars',
      remote_save_count: 5,
      local_save_count: 4,
    } as unknown as T;
  }
  if (command === 'get_spark_slot_diffs') {
    const { MOCK_SPARK_DIFFS } = await import('../data/mockData');
    return MOCK_SPARK_DIFFS as unknown as T;
  }
  if (command === 'sync_saves_with_spark') {
    return {
      pulled: 1,
      pushed: 1,
      conflicts: 0,
      unchanged: 3,
      held_back: 0,
      message: 'Sync complete: 1 pulled from iOS, 1 pushed to iOS, 0 conflicts.',
    } as unknown as T;
  }
  if (command === 'reconcile_cloud_reading_time') {
    return {
      games_updated: 1,
      total_seconds_synced: 1800,
      sessions_created: 1,
      message: 'Synced 30m of reading time from iCloud Spark saves across 1 title.',
    } as unknown as T;
  }
  if (command === 'resolve_spark_slot') {
    const action = args?.action === 'pull_spark' ? 'Applied save from Spark iOS' : 'Pushed local save to Spark iOS';
    return `${action} for slot ${args?.slot_name || args?.slotName || ''}` as unknown as T;
  }
  if (command === 'get_route_guide') {
    const { MOCK_ROUTE_GUIDE } = await import('../data/mockData');
    return MOCK_ROUTE_GUIDE as unknown as T;
  }
  if (command === 'scan_game_routes') {
    const { MOCK_GAMES, MOCK_ROUTE_MAP } = await import('../data/mockData');
    const game = MOCK_GAMES.find((g) => g.id === (args?.gameId || args?.game_id));
    if (game && game.engine !== 'renpy') {
      throw new Error("Scanning routes from game files is only supported for Ren'Py games.");
    }
    return MOCK_ROUTE_MAP as unknown as T;
  }
  // In-memory routes and decisions for browser / mock mode, seeded once per page load.
  if (command.includes('game_route')) {
    const g = globalThis as any;
    if (!g.__shelfRoutes) {
      const { MOCK_ROUTES, MOCK_ROUTE_CHOICES } = await import('../data/mockData');
      g.__shelfRoutes = MOCK_ROUTES.map((r) => ({ ...r }));
      g.__shelfRouteChoices = MOCK_ROUTE_CHOICES.map((c) => ({ ...c }));
    }
    const gid = args?.gameId || args?.game_id;
    const upsert = (key: string, row: any) => {
      const list = g[key] as any[];
      const i = list.findIndex((x) => x.id === row.id);
      if (i >= 0) list[i] = { ...row };
      else list.push({ ...row });
    };
    const remove = (key: string) => {
      g[key] = (g[key] as any[]).filter((x) => x.id !== args?.id);
    };
    if (command === 'list_game_routes') {
      return (g.__shelfRoutes as any[]).filter((r) => r.game_id === gid) as unknown as T;
    }
    if (command === 'list_game_route_choices') {
      return (g.__shelfRouteChoices as any[]).filter((c) => c.game_id === gid) as unknown as T;
    }
    if (command === 'upsert_game_route') upsert('__shelfRoutes', args?.route);
    if (command === 'upsert_game_route_choice') upsert('__shelfRouteChoices', args?.choice);
    if (command === 'delete_game_route') {
      remove('__shelfRoutes');
      for (const c of g.__shelfRouteChoices as any[]) if (c.route_id === args?.id) c.route_id = null;
    }
    if (command === 'delete_game_route_choice') remove('__shelfRouteChoices');
    if (command === 'clear_game_routes') {
      const snapshot = {
        routes: (g.__shelfRoutes as any[]).filter((r) => r.game_id === gid),
        choices: (g.__shelfRouteChoices as any[]).filter((c) => c.game_id === gid),
      };
      g.__shelfRoutes = (g.__shelfRoutes as any[]).filter((r) => r.game_id !== gid);
      g.__shelfRouteChoices = (g.__shelfRouteChoices as any[]).filter((c) => c.game_id !== gid);
      return snapshot as unknown as T;
    }
    if (command === 'save_game_routes_batch') {
      const rows = [...(args?.routes ?? []), ...(args?.choices ?? [])];
      if (rows.some((x: any) => x.game_id !== gid)) throw new Error('A row belongs to another game.');
      for (const r of args?.routes ?? []) upsert('__shelfRoutes', r);
      for (const c of args?.choices ?? []) upsert('__shelfRouteChoices', c);
    }
    if (command === 'set_game_route_spoiler_policy') {
      const { MOCK_GAMES } = await import('../data/mockData');
      const game = MOCK_GAMES.find((x) => x.id === gid);
      if (game) game.route_spoiler_policy = args?.policy ?? null;
    }
    return undefined as unknown as T;
  }
  if (command === 'set_game_length_override') {
    const { MOCK_GAMES } = await import('../data/mockData');
    const game = MOCK_GAMES.find((g) => g.id === (args?.gameId || args?.game_id));
    if (!game) throw new Error('Game not found');
    const minutes = args?.minutes ?? null;
    if (minutes != null && (minutes < 1 || minutes > 60000)) {
      throw new Error('Length must be between 1 minute and 1,000 hours.');
    }
    game.length_override_minutes = minutes;
    return game as unknown as T;
  }
  if (command === 'set_game_progress_offset') {
    const { MOCK_GAMES } = await import('../data/mockData');
    const game = MOCK_GAMES.find((g) => g.id === (args?.gameId || args?.game_id));
    if (!game) throw new Error('Game not found');
    game.progress_offset_minutes = args?.minutes ?? null;
    return game as unknown as T;
  }
  if (command === 'estimate_game_script_length') {
    const { MOCK_GAMES, MOCK_SCRIPT_LENGTH } = await import('../data/mockData');
    const game = MOCK_GAMES.find((g) => g.id === (args?.gameId || args?.game_id));
    if (!game) throw new Error('Game not found');
    if (game.engine !== 'renpy') {
      throw new Error('Estimating length from game scripts is not supported for this engine.');
    }
    game.script_length_minutes = MOCK_SCRIPT_LENGTH.minutes;
    game.script_word_count = MOCK_SCRIPT_LENGTH.word_count;
    return MOCK_SCRIPT_LENGTH as unknown as T;
  }
  if (command === 'list_reading_sessions') {
    const { MOCK_SESSIONS } = await import('../data/mockData');
    const gid = args?.game_id || args?.gameId;
    if (gid) {
      return MOCK_SESSIONS.filter((s) => s.game_id === gid) as unknown as T;
    }
    return MOCK_SESSIONS as unknown as T;
  }
  if (command === 'delete_reading_session' || command === 'update_reading_session_notes') {
    return undefined as unknown as T;
  }
  if (command === 'refresh_played_portraits') return false as T;
  if (command === 'list_game_characters' || command === 'refresh_game_characters' || command === 'scan_game_characters') {
    const { MOCK_CHARACTERS } = await import('../data/mockData');
    const gid = args?.game_id || args?.gameId;
    if (gid) {
      return MOCK_CHARACTERS.filter((c) => c.game_id === gid) as unknown as T;
    }
    return MOCK_CHARACTERS as unknown as T;
  }
  if (
    command === 'delete_game_character' ||
    command === 'clear_game_characters' ||
    command === 'pin_character_save' ||
    command === 'upsert_game_character' ||
    command === 'update_character_notes' ||
    command === 'toggle_character_met'
  ) {
    return undefined as unknown as T;
  }
  if (command === 'list_game_music' || command === 'extract_game_music') {
    const { MOCK_TRACKS } = await import('../data/mockData');
    const gid = args?.game_id || args?.gameId;
    return (gid === '1' ? MOCK_TRACKS : []) as unknown as T;
  }
  if (command === 'open_game_music_folder' || command === 'clear_game_music') {
    return undefined as unknown as T;
  }
  if (command === 'get_shelf_lists') {
    return mockCollections() as unknown as T;
  }
  if (command === 'create_shelf_list') {
    const col = {
      id: `list-${Date.now()}`,
      name: (args?.name as string) || 'Collection',
      position: mockCollections().length,
      created_at: new Date().toISOString(),
      game_ids: [] as string[],
    };
    mockCollections().push(col);
    return col as unknown as T;
  }
  if (command === 'rename_shelf_list') {
    const c = mockCollections().find((x) => x.id === args?.id);
    if (c && args?.name) c.name = String(args.name);
    return (c || null) as unknown as T;
  }
  if (command === 'delete_shelf_list') {
    const arr = mockCollections();
    const i = arr.findIndex((x) => x.id === args?.id);
    if (i >= 0) arr.splice(i, 1);
    return undefined as unknown as T;
  }
  if (command === 'add_games_to_shelf_list') {
    const id = args?.list_id || args?.listId;
    const ids: string[] = args?.game_ids || args?.gameIds || [];
    const c = mockCollections().find((x) => x.id === id);
    if (c) {
      for (const g of ids) {
        if (!c.game_ids.includes(g)) c.game_ids.push(g);
      }
    }
    return (c || null) as unknown as T;
  }
  if (command === 'remove_games_from_shelf_list') {
    const id = args?.list_id || args?.listId;
    const ids: string[] = args?.game_ids || args?.gameIds || [];
    const c = mockCollections().find((x) => x.id === id);
    if (c) {
      c.game_ids = c.game_ids.filter((g) => !ids.includes(g));
    }
    return (c || null) as unknown as T;
  }
  if (command === 'check_folder_is_batch') {
    return false as unknown as T;
  }
  if (command === 'scan_batch_sources') {
    return {
      scanId: String(args?.scanId || 'mock-scan'),
      candidates: [],
      unsupportedArchives: [],
      scannedDirs: 0,
      cancelled: false,
    } as unknown as T;
  }
  if (
    command === 'cancel_batch_scan' ||
    command === 'cancel_batch_import' ||
    command === 'cancel_vndb_enrichment'
  ) {
    return undefined as unknown as T;
  }
  if (command === 'commit_batch_import') {
    return {
      importedGames: [],
      failures: [],
      cancelled: false,
      vndbEnrichmentStarted: false,
    } as unknown as T;
  }
  if (command === 'start_vndb_enrichment') {
    return 0 as unknown as T;
  }

  return null as unknown as T;
}
