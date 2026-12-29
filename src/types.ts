export interface Game {
  id: string;
  title: string;
  engine: 'renpy' | 'rpgmaker' | 'unity' | 'kirikiri' | 'tyrano' | 'godot' | 'other';
  path: string;
  cover_image: string | null;
  vndb_id: string | null;
  status: 'unread' | 'reading' | 'finished' | 'dropped' | 'on_hold';
  dev_status: 'unknown' | 'in_development' | 'completed' | 'abandoned';
  rating: number | null;
  notes: string | null;
  date_added: string;
  last_played: string | null;
  play_time_secs: number;
  version: string | null;
  itch_url: string | null;
  patreon_url: string | null;
  last_update_check_at: string | null;
  vndb_rating: number | null;
  vndb_description: string | null;
  developer: string | null;
  publishers: string | null;
  vndb_length: string | null;
  vndb_relations: string | null;
  /** When true, home/tmp/config writes are confined under VNCove app data. */
  sandboxed: boolean;
  missing_build?: boolean;
  managed_install: boolean;
  block_network: boolean;
  pinned_runtime: string | null;
  override_annoyances: boolean;
  a11y_tts: boolean;
  a11y_fonts: boolean;
  a11y_translate: boolean;
  auto_extract_art: boolean;
  auto_extract_music: boolean;
  tweaks?: string | null;
  keep_old_versions?: KeepOldVersionsPolicy | string | null;
  route_tracking_mode?: 'romance' | 'branching' | 'endings' | 'custom' | string | null;
  /** How the Routes view hides spoilers. Unset behaves as 'marked'. */
  route_spoiler_policy?: RouteSpoilerPolicy | string | null;
  /** Reader-set typical length (minutes). Beats VNDB length and the script estimate. */
  length_override_minutes?: number | null;
  /** Length estimated from the game's own script, all routes (minutes). */
  script_length_minutes?: number | null;
  /** Words of dialogue, narration and choices behind the script estimate. */
  script_word_count?: number | null;
  /** Minutes of story credited on top of tracked play time (read elsewhere / skipped ahead). */
  progress_offset_minutes?: number | null;
  tags: string[];
}

export type KeepOldVersionsPolicy = 'ask' | 'always' | 'never';

export interface RenpyTweaks {
  // Startup & Display
  skip_splashscreen: boolean;
  force_windowed: boolean;
  crisp_retina_text: boolean;

  // Flow & Skipping
  skip_unseen: boolean;
  skip_after_choices: boolean;
  fast_skip: boolean;
  bypass_hard_pauses: boolean;
  instant_text: boolean;
  autosave_on_choice: boolean;

  // Navigation & Safety Nets
  restore_rollback: boolean;
  extended_history: boolean;
  developer_tools: boolean;

  // Typography & Visual Accessibility
  dyslexic_font: boolean;
  larger_text: boolean;
  high_contrast_text: boolean;
  solid_textbox: boolean;
  auto_forward_pacing: boolean;

  // Hardware & Audio
  disable_joystick: boolean;
  audio_buffer_fix: boolean;
  offline_mode: boolean;
}

/** What a title has until the reader ticks something: the game as it is. */
export const DEFAULT_RENPY_TWEAKS: RenpyTweaks = {
  skip_splashscreen: false,
  force_windowed: false,
  crisp_retina_text: false,
  skip_unseen: false,
  skip_after_choices: false,
  fast_skip: false,
  bypass_hard_pauses: false,
  instant_text: false,
  autosave_on_choice: false,
  restore_rollback: false,
  extended_history: false,
  developer_tools: false,
  dyslexic_font: false,
  larger_text: false,
  high_contrast_text: false,
  solid_textbox: false,
  auto_forward_pacing: false,
  disable_joystick: false,
  audio_buffer_fix: false,
  offline_mode: false,
};

export const RECOMMENDED_RENPY_TWEAKS: RenpyTweaks = {
  skip_splashscreen: true,
  force_windowed: false,
  crisp_retina_text: true,
  skip_unseen: false,
  skip_after_choices: false,
  fast_skip: false,
  bypass_hard_pauses: false,
  instant_text: false,
  autosave_on_choice: true,
  restore_rollback: true,
  extended_history: true,
  developer_tools: false,
  dyslexic_font: false,
  larger_text: false,
  high_contrast_text: true,
  solid_textbox: false,
  auto_forward_pacing: false,
  disable_joystick: true,
  audio_buffer_fix: false,
  offline_mode: false,
};

export const SPEEDRUN_RENPY_TWEAKS: RenpyTweaks = {
  skip_splashscreen: true,
  force_windowed: false,
  crisp_retina_text: false,
  skip_unseen: true,
  skip_after_choices: true,
  fast_skip: true,
  bypass_hard_pauses: true,
  instant_text: true,
  autosave_on_choice: true,
  restore_rollback: true,
  extended_history: true,
  developer_tools: false,
  dyslexic_font: false,
  larger_text: false,
  high_contrast_text: false,
  solid_textbox: false,
  auto_forward_pacing: true,
  disable_joystick: true,
  audio_buffer_fix: false,
  offline_mode: false,
};

export const DEV_DEBUG_RENPY_TWEAKS: RenpyTweaks = {
  ...DEFAULT_RENPY_TWEAKS,
  developer_tools: true,
  restore_rollback: true,
  skip_unseen: true,
};

export function parseRenpyTweaks(raw?: string | null): RenpyTweaks {
  if (!raw) return { ...DEFAULT_RENPY_TWEAKS };
  try {
    const parsed = typeof raw === 'string' ? JSON.parse(raw) : raw;
    return {
      ...DEFAULT_RENPY_TWEAKS,
      ...parsed,
    };
  } catch {
    return { ...DEFAULT_RENPY_TWEAKS };
  }
}

export function countActiveRenpyTweaks(tweaks: RenpyTweaks): number {
  return Object.values(tweaks).filter(Boolean).length;
}

export interface GameFeatureOptions {
  sandboxed: boolean;
  managed_install: boolean;
  block_network: boolean;
  pinned_runtime: string | null;
  override_annoyances: boolean;
  a11y_tts: boolean;
  a11y_fonts: boolean;
  a11y_translate: boolean;
  auto_extract_art: boolean;
  auto_extract_music: boolean;
  tweaks?: string | null;
}

export const defaultFeatureOptions = (sandbox = true): GameFeatureOptions => ({
  sandboxed: sandbox,
  managed_install: true,
  block_network: true,
  pinned_runtime: null,
  override_annoyances: false,
  a11y_tts: false,
  a11y_fonts: false,
  a11y_translate: false,
  auto_extract_art: false,
  auto_extract_music: false,
  tweaks: null,
});

export function optionsFromGame(g: Game): GameFeatureOptions {
  return {
    sandboxed: Boolean(g.sandboxed),
    managed_install: Boolean(g.managed_install),
    block_network: Boolean(g.block_network),
    pinned_runtime: g.pinned_runtime ?? null,
    override_annoyances: Boolean(g.override_annoyances),
    a11y_tts: Boolean(g.a11y_tts),
    a11y_fonts: Boolean(g.a11y_fonts),
    a11y_translate: Boolean(g.a11y_translate),
    auto_extract_art: Boolean(g.auto_extract_art),
    auto_extract_music: Boolean(g.auto_extract_music),
    tweaks: g.tweaks ?? null,
  };
}

export type EngineId =
  | 'renpy'
  | 'rpgmaker'
  | 'unity'
  | 'kirikiri'
  | 'tyrano'
  | 'godot'
  | 'other';

export interface CoreCapabilities {
  saves_supported: boolean;
  continue_supported: boolean;
  load_slot_supported: boolean;
  runtime_pin: boolean;
  a11y_tts: boolean;
  override_annoyances: boolean;
  progress_dialogue: boolean;
  progress_manual: boolean;
  host_runtime_match: boolean;
  translate_batch: boolean;
  fonts_layer: boolean;
  art_gallery: boolean;
  music_extractor: boolean;
  /** Can read the cast out of the game's own files. */
  character_scan?: boolean;
}

export interface ReadingToolsStatus {
  fonts_active: boolean;
  translation_active: boolean;
  translation_lang: string | null;
  translation_lines: number;
  translation_has_pack: boolean;
  detected_engine_version: string | null;
  project_root: string | null;
}

export interface TextUnit {
  id: string;
  source: string;
  file: string;
  line: number;
  context?: string | null;
}

export interface CoreInfo {
  id: string;
  label: string;
  capabilities: CoreCapabilities;
}

export interface SaveSlot {
  id: string;
  game_id: string;
  slot_name: string;
  file_path: string;
  screenshot: string | null;
  timestamp: string;
  is_backup: boolean;
  display_name?: string | null;
  kind?: string;
  size_bytes?: number;
  play_time_secs?: number | null;
  load_slot_id?: string | null;
  save_dir?: string | null;
  page_name?: string | null;
}

export interface SavesListing {
  slots: SaveSlot[];
  save_dirs: string[];
  engine: string;
  capabilities: CoreCapabilities;
  note?: string | null;
  /** Where the newest live save was found. Null when no live save has been found yet. */
  save_location?: SaveLocation | null;
}

/** The title's VNCove sandbox, its install folder, or anywhere else on this computer. */
export type SaveLocationKind = 'sandbox' | 'game_folder' | 'host';

/** The folder that holds a title's newest live save, and what kind of folder it is. */
export interface SaveLocation {
  kind: SaveLocationKind;
  path: string;
}

export type SparkSlotStatus = 'conflict' | 'unreadable' | 'in_sync' | 'local_newer' | 'spark_newer' | 'local_only' | 'spark_only';

export interface SparkSlotDiff {
  slot_key: string;
  display_name: string;
  local_slot: SaveSlot | null;
  remote_slot: SaveSlot | null;
  status: SparkSlotStatus;
  delta_seconds: number;
  delta_description: string;
}

export interface CloudReconcileResult {
  games_updated: number;
  total_seconds_synced: number;
  sessions_created: number;
  message: string;
}


export interface DetectedUpdate {
  id: number;
  game_id: string;
  version: string | null;
  notes: string | null;
  source: string | null;
  url: string | null;
  detected_at: string | null;
  status: 'pending' | 'applied' | 'dismissed' | 'superseded' | string;
}

export interface GameLink {
  id: string;
  game_id: string;
  provider: string;
  url: string;
  label: string | null;
  role: string;
  check_mode: string;
  extra_json: string | null;
  is_primary_update: boolean;
}

export interface ReadingSession {
  id: string;
  game_id: string;
  started_at: string;
  ended_at: string;
  duration_secs: number;
  notes?: string | null;
}

export interface DailyReadingStat {
  date: string; // YYYY-MM-DD
  total_secs: number;
  session_count: number;
}

/**
 * off: show everything. marked: hide routes flagged as spoilers. unreached: hide every
 * route not yet reached. Routes already reached are never hidden.
 */
export type RouteSpoilerPolicy = 'off' | 'marked' | 'unreached';

export function routeSpoilerPolicy(value?: string | null): RouteSpoilerPolicy {
  return value === 'off' || value === 'unreached' ? value : 'marked';
}

export interface GameRoute {
  id: string;
  game_id: string;
  character_id?: string | null;
  route_name: string;
  ending_type: 'good' | 'bad' | 'normal' | 'true' | 'other' | string;
  status: 'unlocked' | 'in_progress' | 'completed' | string;
  sort_order: number;
  notes?: string | null;
  save_file_path?: string | null;
  save_slot_id?: string | null;
  save_name?: string | null;
  save_checkpoint_type?: 'start' | 'end' | 'decision' | 'bad_end' | 'checkpoint' | string | null;
  /** Reader-marked spoiler: hidden in the Routes view until reached or revealed. */
  is_spoiler?: boolean;
  /** The script-scan route this was added from, so progress read from the game can find it. */
  script_key?: string | null;
}

/** A route the script scan proposes. Nothing is stored until the reader accepts it. */
export interface ProposedRoute {
  key: string;
  name: string;
  ending_type: string;
  character_id?: string | null;
  confidence: 'high' | 'medium' | 'low' | string;
  reason: string;
  labels: number;
  word_count: number;
  suggested: boolean;
  /** Scenes of this route the reader has seen, from the game's own progress file. */
  seen_labels?: number;
  /** The reader has reached one of this route's last scenes. */
  finished?: boolean;
}

export interface ProposedDecision {
  key: string;
  choice_text: string;
  prompt?: string | null;
  effect: 'good' | 'bad' | 'route_lock' | 'neutral' | string;
  outcome?: string | null;
  route_key?: string | null;
  character_id?: string | null;
  label: string;
  /** "Day 12" or "Chapter 3" from the scene name; empty when it says nothing. */
  group?: string;
  /** The reader has certainly been offered this choice, per the game's progress file. */
  seen?: boolean;
}

/** Draft route map read from a Ren'Py game's scripts. */
export interface RouteMap {
  shape: 'selector' | 'endings' | 'linear' | string;
  routes: ProposedRoute[];
  decisions: ProposedDecision[];
  notes: string[];
  stats: {
    script_files: number;
    labels: number;
    story_labels: number;
    menus: number;
    choices: number;
    endings: number;
    flavour_menus: number;
  };
  /** The game's progress file was found, so `seen_labels` / `finished` mean something. */
  progress_found?: boolean;
  seen_total?: number;
  /** Choices in scenes the reader has seen that they may or may not have been offered. */
  unclear_choices?: number;
  /** Every progress-file label key (for Art Shelf soft-unlock matching). */
  seen_keys?: string[];
}

/** How far the reader is into each scanned route, read from the game's progress file. */
export interface RouteProgressReport {
  found: boolean;
  seen_total: number;
  routes: Array<{
    key: string;
    name: string;
    character_id?: string | null;
    seen: number;
    total: number;
    finished: boolean;
  }>;
}

export interface GameRouteChoice {
  id: string;
  game_id: string;
  route_id?: string | null;
  character_id?: string | null;
  choice_text: string;
  choice_type: 'good' | 'bad' | 'neutral' | 'route_lock' | string;
  consequence_notes?: string | null;
  save_slot_id?: string | null;
  sort_order: number;
}

/** Everything a route reset removed, kept so it can be undone. */
export interface RouteSnapshot {
  routes: GameRoute[];
  choices: GameRouteChoice[];
}

export interface GameCharacter {
  id: string;
  game_id: string;
  vndb_id?: string | null;
  name: string;
  original_name?: string | null;
  role: 'protagonist' | 'primary' | 'main' | 'side' | 'appears' | string;
  voice_actor?: string | null;
  description?: string | null;
  image_url?: string | null;
  blood_type?: string | null;
  height?: number | null;
  spoiler_level: number; // 0 = basic, 1 = minor, 2 = full
  notes?: string | null;
  sort_order: number;
  aliases?: string | null;
  revealed_name?: string | null;
  is_met: boolean;
  user_notes?: string | null;
  pinned_save_id?: string | null;
}

export interface BatchUpdateCheckResult {
  checked: number;
  found: number;
  errors: number;
  failures?: [gameId: string, message: string][];
  results: UpdateCheckResult[];
}

export interface UpdateCheckResult {
  game_id: string;
  source: string;
  current_version: string | null;
  remote_version: string | null;
  remote_url: string | null;
  has_update: boolean;
  message: string;
  /** The reader skipped this version. Newer versions are reported normally. */
  skipped?: boolean;
}

export interface SourcePreview {
  source_path: string;
  is_zip: boolean;
  engine: string;
  title: string;
  version: string | null;
  query_titles: string[];
  developer: string | null;
}

export interface RenpySdk {
  id: string;
  label: string;
  path: string;
  version?: string | null;
}

/** From `suited_renpy_sdk`. */
export interface SuitedRuntime {
  /** The version of Ren'Py the title was made with, if its files say so. */
  version: string | null;
  /** The registered SDK of the same series. */
  path: string | null;
  /** VNCove can download one that suits it. */
  in_catalog: boolean;
  /** What the title was last played on, if all registered SDKs of its series are older. */
  newer_than_registered?: string | null;
}

export type RenpySdkTier = 'current' | 'durable' | 'bridge' | 'legacy';

export interface RenpySdkCatalogEntry {
  version: string;
  label: string;
  blurb: string;
  tier: RenpySdkTier;
  approx_mb: number;
  download_url: string;
  installed: boolean;
  installed_id: string | null;
  installed_path: string | null;
}

export interface SpriteLayout {
  size?: [number, number] | null;
  offsets: [number, number][];
  mirror: boolean;
}

export interface GalleryImage {
  spriteLayout?: SpriteLayout;
  id?: string;
  game_id?: string;
  file_path?: string;
  path: string;
  file_name?: string;
  name: string;
  /** Relative folder under gallery (e.g. images/cg). Empty for root. */
  folder?: string;
  /** cg | bg | sprite | event | ui | other */
  category?: string;
  character_id?: string | null;
  character_name?: string | null;
  spoiler_level?: 0 | 1 | 2;
  is_favorite?: boolean;
  is_unlocked?: boolean;
  width?: number | null;
  height?: number | null;
  file_size_bytes?: number | null;
  palette_json?: string | null;
  user_notes?: string | null;
  source?: 'local' | 'vndb' | 'user_screenshot' | string;
  created_at?: string;
}

export interface TrackItem {
  path: string;
  name: string;
  title: string;
  folder: string;
  category: string;
  format: string;
  duration_secs: number | null;
  size_bytes: number;
}

/** What to tell the reader before a title's first launch, or after its files changed. */
export interface LaunchApproval {
  /** Passed back to `launch_game`. It stands for exactly the files described here. */
  token: string;
  changed: boolean;
  downloaded: boolean;
  /** Space that the private copy can take which opening this title makes. */
  copy_bytes: number | null;
  /** The most serious ones first. */
  findings: string[];
  /** How many there are in all, which can be more. */
  findings_count: number;
}

/** A copy that a sandboxed title runs from, because its story changes its own files. */
export interface PrivateCopy {
  /** The folder that the story changes, once there is a copy. */
  path: string | null;
  /** How much space it can take. */
  bytes: number;
  /** It takes up space only where it differs from the installed game. */
  shares_space: boolean;
}

export type ProtectionLevel = 'contained' | 'partial' | 'off' | 'blocked';

/** What is enforced for a title on this system, worded by the backend. */
export interface Protection {
  level: ProtectionLevel;
  summary: string;
  details: { topic: string; enforced: boolean; text: string }[];
}

export interface SandboxInfo {
  sandboxed: boolean;
  path: string | null;
  size_bytes: number;
  block_network: boolean;
}

export type SignatureKind =
  | { apple_developer: string }
  | 'ad_hoc'
  | 'unsigned'
  | 'unknown';

export type SecuritySeverity = 'nothing_found' | 'advisory' | 'flagged';

export interface SecurityAnomaly {
  /** Empty for a finding about the whole game. */
  file_path: string;
  description: string;
  is_critical: boolean;
}

export interface SecurityReport {
  severity: SecuritySeverity;
  signature: SignatureKind;
  /** The most serious ones first. */
  anomalies: SecurityAnomaly[];
  /** How many there are in all, which can be more. */
  anomaly_count: number;
  scanned_files_count: number;
}

export interface VndbResult {
  id: string;
  title: string;
  description: string | null;
  rating: number | null;
  votecount?: number | null;
  image_url: string | null;
  tags: string[];
  developer?: string | null;
  dev_status_label?: string | null;
}

export interface MatchCandidate {
  id: string;
  title: string;
  score: number;
  developer: string | null;
  description: string | null;
  image_url: string | null;
  dev_status_label: string | null;
  matched_query: string;
  rating?: number | null;
  votecount?: number | null;
}

export interface VndbSuggestion {
  extracted_title: string;
  query_titles: string[];
  candidates: MatchCandidate[];
  auto_linked_id: string | null;
}

/** Partial game update — backend merges onto existing row. */
export interface UpdateGame {
  id: string;
  title?: string;
  engine?: string;
  path?: string;
  cover_image?: string | null;
  vndb_id?: string | null;
  status?: Game['status'];
  dev_status?: Game['dev_status'];
  rating?: number | null;
  notes?: string | null;
  last_played?: string | null;
  play_time_secs?: number;
  version?: string | null;
  itch_url?: string | null;
  patreon_url?: string | null;
  vndb_rating?: number | null;
  vndb_description?: string | null;
  developer?: string | null;
  publishers?: string | null;
  vndb_length?: string | null;
  vndb_relations?: string | null;
  sandboxed?: boolean;
  managed_install?: boolean;
  block_network?: boolean;
  pinned_runtime?: string | null;
  override_annoyances?: boolean;
  a11y_tts?: boolean;
  a11y_fonts?: boolean;
  a11y_translate?: boolean;
  auto_extract_art?: boolean;
  auto_extract_music?: boolean;
  tweaks?: string | null;
  keep_old_versions?: KeepOldVersionsPolicy | string | null;
  tags?: string[];
}

export interface CommitImportRequest {
  source_path: string;
  title: string;
  engine?: string | null;
  version?: string | null;
  developer?: string | null;
  dev_status?: string | null;
  notes?: string | null;
  vndb_id?: string | null;
  itch_url?: string | null;
  patreon_url?: string | null;
  options: GameFeatureOptions;
  /** The reader saw the titles it could be and said that it is none of them. */
  is_another_game?: boolean;
}

export interface UpdateInstallRequest {
  game_id: string;
  source_path: string;
  title?: string | null;
  version?: string | null;
  developer?: string | null;
  dev_status?: string | null;
  vndb_id?: string | null;
  itch_url?: string | null;
  patreon_url?: string | null;
  options?: GameFeatureOptions | null;
  keep_old_version?: boolean;
  keep_old_versions?: KeepOldVersionsPolicy | string | null;
}

export interface ImportLibraryMatch {
  game: Game;
  match_kind: 'demo_upgrade' | 'demo_companion' | 'duplicate' | 'update' | 'path' | 'title' | 'vndb' | string;
  score: number;
  reason: string;
}

export interface UpgradeDemoResult {
  game: Game;
  saves_transferred: number;
  backups_transferred: number;
  play_time_transferred_secs: number;
  demo_archived: boolean;
}

export interface SaveMigrationSummary {
  conflicts_skipped?: number;
  saves_copied: number;
  backups_copied: number;
  thumbs_copied: number;
  sandbox_copied: boolean;
}

export interface FindImportMatchesRequest {
  source_path: string;
  title?: string | null;
  vndb_id?: string | null;
  version?: string | null;
}

export interface LaunchResult {
  pid: number | null;
  program: string;
  confirmed: boolean;
  soft_confirm: boolean;
  message: string;
}

export interface LaunchProgressPayload {
  stage: string;
  message: string;
}

export interface ICloudSparkGameCandidate {
  folder_name: string;
  title: string;
  engine: string;
  save_count: number;
  latest_save_time: string | null;
  itch_url: string | null;
  already_in_library: boolean;
  is_installed: boolean;
  local_game_id: string | null;
  has_screenshot: boolean;
}

export interface ICloudDownloadProgress {
  folder_name: string;
  title: string;
  percent: number;
  message: string;
  /** Only a download can be stopped, and not the unpacking after it. */
  can_cancel: boolean;
}

/** Which folder VNCove uses for the sync folder that the reader chose. */
export interface SyncFolder {
  path: string;
  /** It is the `Saves` folder in the chosen one. */
  is_inner: boolean;
  /** The `Saves` folder has saves too, which VNCove does not see. */
  unseen: string | null;
}

/** What copying from Spark did. */
export interface SparkPullReport {
  /** Titles whose saves were copied. */
  copied: number;
  /** Games that were downloaded. */
  downloaded: number;
  /** The IDs of the titles that are new in the library. */
  added: string[];
  failed: { title: string; saves_copied: boolean; reason: string }[];
  /** The reader stopped it before the end. */
  cancelled?: boolean;
}

/** Result of `estimate_game_script_length` (story text counted from the game's scripts). */
export interface ScriptLengthEstimate {
  word_count: number;
  dialogue_lines: number;
  narration_lines: number;
  choice_count: number;
  script_files: number;
  words_per_minute: number;
  minutes: number;
}

export type BatchCandidateStatus =
  | 'new'
  | 'already_installed'
  | 'update'
  | 'demo_upgrade'
  | 'demo_companion';

export interface BatchScanCandidate {
  id: string;
  source_path: string;
  relative_path: string;
  is_zip: boolean;
  title: string;
  version: string | null;
  engine: string;
  query_titles: string[];
  confidence: 'high' | 'low' | string;
  status: BatchCandidateStatus;
  matched_game_id: string | null;
  matched_game_title: string | null;
  match_reason: string | null;
  /** The title that has only the saves of this game, for the reader to agree to. */
  joins?: { id: string; title: string } | null;
  duplicate_in_batch: boolean;
  selected_by_default: boolean;
}

export interface BatchScanProgress {
  scanId: string;
  scannedDirs: number;
  foundCount: number;
  unsupportedArchives: number;
  currentPath: string;
}

export interface BatchScanSummary {
  scanId: string;
  candidates: BatchScanCandidate[];
  unsupportedArchives: string[];
  scannedDirs: number;
  cancelled: boolean;
}

export interface BatchImportItem {
  source_path: string;
  title: string;
  engine: string;
  version: string | null;
  is_zip: boolean;
  /** The title with only saves that this is the game for, if the reader agreed to that. */
  join_game_id?: string | null;
}

export interface BatchImportRequest {
  items: BatchImportItem[];
  copy_folders: boolean;
  sandboxed: boolean;
  collection_id: string | null;
  auto_match_vndb: boolean;
}

export interface BatchImportProgress {
  completed: number;
  total: number;
  currentTitle: string;
  stage: 'importing' | 'extracting' | 'copying' | 'done' | string;
  succeeded: number;
  failed: number;
  itemCurrent?: number;
  itemTotal?: number;
}

export interface BatchImportFailure {
  sourcePath: string;
  title: string;
  error: string;
}

export interface BatchImportSummary {
  importedGames: Game[];
  failures: BatchImportFailure[];
  cancelled: boolean;
  vndbEnrichmentStarted: boolean;
}

export interface VndbEnrichmentProgress {
  done: number;
  total: number;
  linked: number;
  skipped: number;
  currentTitle: string;
  active: boolean;
}

/** A message to PostHog exactly as it is sent. See `src-tauri/src/telemetry/message.rs`. */
export interface ReportMessage {
  event: string;
  uuid: string;
  timestamp: string;
  properties: Record<string, unknown>;
  [field: string]: unknown;
}

/** The reader's choices about crash reports and usage counts, and what became of the messages. */
export interface Reports {
  crash: boolean;
  usage: boolean;
  waiting: ReportMessage[];
  sent: ReportMessage[];
  /** Something may have been sent, so there is something to delete. */
  contacted: boolean;
  /** A deletion request that couldn't be sent yet. */
  deletion_waiting: boolean;
  /** Whether this build of VNCove sends anything at all. */
  sends: boolean;
}

/** What a bug report can say about this computer and recent crashes. */
export interface Problem {
  computer: { app_version: string; system: string; system_version: string; processor: string };
  /** VNCove closed unexpectedly the last time, and the reader hasn't answered yet. */
  unexpected: boolean;
  crashed_version: string | null;
  crashes: { fault: string; place: string; trace: string[] }[];
}

export type CountedFeature = 'save_manager' | 'art_shelf' | 'music_shelf' | 'translate' | 'journal';
