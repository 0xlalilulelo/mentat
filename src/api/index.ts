// Typed wrappers over Tauri's `invoke`. Tauri v2 maps camelCase JS arg keys to
// snake_case Rust parameters automatically, so we pass camelCase here.
import { invoke } from "@tauri-apps/api/core";
import type {
  BackupReport,
  BundledPack,
  ConsolidationItem,
  CurriculumStats,
  CycleBrief,
  CycleDeleteReport,
  CycleDetails,
  CycleImportReport,
  CycleTarget,
  Dashboard,
  Deck,
  DurabilityStatus,
  ForwardPlan,
  Graph,
  GradeOutcome,
  GradePreview,
  LeechCard,
  LinkScan,
  Highlight,
  MasteryAssessment,
  MemoryPalace,
  Module,
  ModuleBrief,
  ModuleContext,
  NoteDetail,
  Note,
  OcclusionBrief,
  OcclusionCard,
  OcclusionRegion,
  OverloadPlan,
  PackImportReport,
  Phase,
  ProgressStats,
  ReadingExtract,
  ReadingSource,
  ReconcileOutcome,
  Resource,
  ResurfacedHighlight,
  RestoreTestResult,
  ReviewCard,
  ReviewQueue,
  SearchHit,
  Session,
  SessionDetail,
  SessionTemplate,
  SubunitPruneReport,
  SubunitSyncReport,
  Settings,
  TagMapReport,
  SnapshotInfo,
  Tag,
  ThemeWorkspace,
  Track,
  TrackTree,
  TodaySummary,
  Unit,
  VaultInfo,
} from "./types";

// ---- Plan / Curriculum ----------------------------------------------------
export const curriculumStats = () => invoke<CurriculumStats>("curriculum_stats");
export const listTracks = () => invoke<Track[]>("list_tracks");
export const getTrackTree = (trackId: number) =>
  invoke<TrackTree>("get_track_tree", { trackId });
export const listModules = () => invoke<ModuleBrief[]>("list_modules");
export const listPhases = () => invoke<Phase[]>("list_phases");
export const createPhase = (input: { name: string; startDate?: string; endDate?: string }) =>
  invoke<Phase>("create_phase", { input });
export const updatePhase = (
  id: number,
  input: { name?: string; startDate?: string | null; endDate?: string | null },
) => invoke<Phase>("update_phase", { id, input });
export const deletePhase = (id: number) => invoke<void>("delete_phase", { id });
export const reorderPhases = (ids: number[]) => invoke<void>("reorder_phases", { ids });
export const setPhaseModules = (phaseId: number, moduleIds: number[]) =>
  invoke<Phase>("set_phase_modules", { phaseId, moduleIds });
export const setModulePrereqs = (moduleId: number, prereqModuleIds: number[]) =>
  invoke<void>("set_module_prereqs", { moduleId, prereqModuleIds });

// ---- Mastery + cross-entity context (PRD §6.2.1, §6.10) -------------------
export const moduleMastery = (moduleId: number) =>
  invoke<MasteryAssessment>("module_mastery", { moduleId });
export const trackMastery = (trackId: number) =>
  invoke<MasteryAssessment[]>("track_mastery", { trackId });
export const applyComputedMastery = (moduleId: number) =>
  invoke<Module>("apply_computed_mastery", { moduleId });
export const moduleContext = (moduleId: number) =>
  invoke<ModuleContext>("module_context", { moduleId });
export const linkNoteEntity = (input: {
  noteId: number;
  entityType: string;
  entityId: number;
  linkType?: string;
}) => invoke<void>("link_note_entity", { input });
export const unlinkNoteEntity = (noteId: number, entityType: string, entityId: number) =>
  invoke<void>("unlink_note_entity", { noteId, entityType, entityId });

export const createTrack = (input: { name: string; description?: string; goal?: string }) =>
  invoke<Track>("create_track", { input });
export const updateTrack = (
  id: number,
  input: { name: string; description?: string; goal?: string },
) => invoke<Track>("update_track", { id, input });
export const archiveTrack = (id: number, archived: boolean) =>
  invoke<void>("archive_track", { id, archived });
export const reorderTracks = (ids: number[]) => invoke<void>("reorder_tracks", { ids });

export const createModule = (trackId: number, input: { name: string; outcome?: string }) =>
  invoke<Module>("create_module", { trackId, input });
export const updateModule = (
  id: number,
  input: { name?: string; outcome?: string; status?: string; masteryLevel?: number },
) => invoke<Module>("update_module", { id, input });
export const deleteModule = (id: number) => invoke<void>("delete_module", { id });
export const reorderModules = (ids: number[]) => invoke<void>("reorder_modules", { ids });
// Completion-driven path (Impl. Update v1.3): re-run the active-set manager, and
// explicitly complete a module (mark done → recompute mastery → rotate in next).
export const reconcileActiveSet = () =>
  invoke<ReconcileOutcome>("reconcile_active_set");
export const completeModule = (id: number) => invoke<Module>("complete_module", { id });
// Check a sub-unit off / back on (Impl. Update v1.4): cascades to the unit and,
// when the unit completes, advances the path. status = "planned" | "done".
export const setSubunitStatus = (id: number, status: string) =>
  invoke<ReconcileOutcome>("set_subunit_status", { id, status });

export const createUnit = (moduleId: number, input: { name: string; resourceId?: number }) =>
  invoke<Unit>("create_unit", { moduleId, input });
export const updateUnit = (
  id: number,
  input: { name?: string; status?: string; resourceId?: number | null },
) => invoke<Unit>("update_unit", { id, input });
export const deleteUnit = (id: number) => invoke<void>("delete_unit", { id });
export const reorderUnits = (ids: number[]) => invoke<void>("reorder_units", { ids });

// ---- Review ---------------------------------------------------------------
export const listDecks = () => invoke<Deck[]>("list_decks");
export const createDeck = (input: {
  name: string;
  trackId?: number | null;
  moduleId?: number | null;
  newPerDay?: number | null;
}) => invoke<Deck>("create_deck", { input });
export const updateDeck = (
  id: number,
  input: {
    name?: string;
    newPerDay?: number | null;
    trackId?: number | null;
    moduleId?: number | null;
  },
) => invoke<Deck>("update_deck", { id, input });
export const deleteDeck = (id: number) => invoke<void>("delete_deck", { id });
export const reviewQueue = (deckId?: number | null) =>
  invoke<ReviewQueue>("review_queue", { deckId: deckId ?? null });
export const nextReviewCard = (excludeDeckId?: number | null, deckId?: number | null) =>
  invoke<ReviewCard | null>("next_review_card", {
    excludeDeckId: excludeDeckId ?? null,
    deckId: deckId ?? null,
  });
export const previewCard = (cardId: number) =>
  invoke<GradePreview[]>("preview_card", { cardId });
export const gradeCard = (cardId: number, rating: number, durationMs?: number) =>
  invoke<GradeOutcome>("grade_card", { input: { cardId, rating, durationMs } });
export const listLeeches = () => invoke<LeechCard[]>("list_leeches");
export const unsuspendLeech = (cardId: number) =>
  invoke<void>("unsuspend_leech", { cardId });
export const setCardMnemonic = (cardId: number, mnemonic: string | null) =>
  invoke<void>("set_card_mnemonic", { cardId, mnemonic });
export const applyTagMapping = (path: string) =>
  invoke<TagMapReport>("apply_tag_mapping", { path });
export const createCard = (input: {
  deckId: number;
  cardType?: string;
  front?: string;
  back?: string;
  clozeText?: string;
}) => invoke<number>("create_card", { input });
export const suspendCard = (cardId: number, suspended: boolean) =>
  invoke<void>("suspend_card", { cardId, suspended });

// ---- Image-occlusion cards (PRD §6.3 [P2]) --------------------------------
export const createOcclusionCard = (input: {
  deckId: number;
  sourcePath: string;
  regions: OcclusionRegion[];
  label?: string;
}) => invoke<number>("create_occlusion_card", { input });
export const previewImage = (path: string) =>
  invoke<string>("preview_image", { path });
export const cardOcclusion = (cardId: number) =>
  invoke<OcclusionCard>("card_occlusion", { cardId });
export const listOcclusionCards = () =>
  invoke<OcclusionBrief[]>("list_occlusion_cards");
export const deleteOcclusionCard = (cardId: number) =>
  invoke<void>("delete_occlusion_card", { cardId });

// ---- Notes ----------------------------------------------------------------
export const listNotes = () => invoke<Note[]>("list_notes");
export const getNote = (id: number) => invoke<NoteDetail>("get_note", { id });
export const createNote = (input: { title?: string; noteType?: string }) =>
  invoke<Note>("create_note", { input });
export const saveNote = (input: {
  id: number;
  title?: string;
  body: string;
  noteType?: string;
}) => invoke<Note>("save_note", { input });
export const deleteNote = (id: number) => invoke<void>("delete_note", { id });
export const noteToCard = (input: {
  noteId: number;
  deckId: number;
  front?: string;
  back?: string;
}) => invoke<number>("note_to_card", { input });

// ---- Library --------------------------------------------------------------
export const listResources = (trackId?: number) =>
  invoke<Resource[]>("list_resources", { trackId: trackId ?? null });
export const getResource = (id: number) => invoke<Resource>("get_resource", { id });
export const setResourceStatus = (id: number, status: string) =>
  invoke<void>("set_resource_status", { id, status });
export const setResourceFile = (id: number, filePath: string | null) =>
  invoke<void>("set_resource_file", { id, filePath });
export const resourceFilePath = (id: number) =>
  invoke<string | null>("resource_file_path", { id });
// Returns the attached file's raw bytes as an ArrayBuffer (tauri::ipc::Response),
// handed straight to epub.js.
export const readResourceFile = (resourceId: number) =>
  invoke<ArrayBuffer>("read_resource_file", { resourceId });
export const setReadingProgress = (
  resourceId: number,
  locator: string | null,
  percent: number | null,
) => invoke<void>("set_reading_progress", { resourceId, locator, percent });
export const readingLocations = (resourceId: number) =>
  invoke<string | null>("reading_locations", { resourceId });
export const setReadingLocations = (resourceId: number, locations: string) =>
  invoke<void>("set_reading_locations", { resourceId, locations });
export const createResource = (input: ResourceInput) =>
  invoke<Resource>("create_resource", { input });
export const updateResource = (id: number, input: ResourceInput) =>
  invoke<Resource>("update_resource", { id, input });
export const deleteResource = (id: number) => invoke<void>("delete_resource", { id });
export const listHighlights = (resourceId: number) =>
  invoke<Highlight[]>("list_highlights", { resourceId });
export const createHighlight = (input: {
  resourceId: number;
  location?: string;
  quote: string;
  note?: string;
}) => invoke<Highlight>("create_highlight", { input });
export const deleteHighlight = (id: number) => invoke<void>("delete_highlight", { id });
export const highlightToCard = (highlightId: number, deckId: number) =>
  invoke<number>("highlight_to_card", { input: { highlightId, deckId } });
export const setResourceResurface = (id: number, everyDays: number | null) =>
  invoke<void>("set_resource_resurface", { id, everyDays });
export const setHighlightProcessed = (id: number, processed: boolean) =>
  invoke<void>("set_highlight_processed", { id, processed });
export const resurfacingToday = (limit?: number) =>
  invoke<ResurfacedHighlight[]>("resurfacing_today", { limit: limit ?? null });

// ---- Incremental reading (PRD §6.5 [P3]) ----------------------------------
export const importReadingText = (input: {
  title: string;
  author?: string;
  body: string;
  trackId?: number | null;
}) => invoke<Resource>("import_reading_text", { input });
export const getReadingText = (resourceId: number) =>
  invoke<string>("get_reading_text", { resourceId });
export const listReadingSources = () => invoke<ReadingSource[]>("list_reading_sources");
export const createExtract = (input: {
  resourceId: number;
  quote: string;
  note?: string;
  location?: string;
  priority?: number;
}) => invoke<ReadingExtract>("create_extract", { input });
export const setExtractPriority = (id: number, priority: number) =>
  invoke<void>("set_extract_priority", { id, priority });
export const readingQueue = (limit?: number) =>
  invoke<ReadingExtract[]>("reading_queue", { limit: limit ?? null });
export const extractToCloze = (highlightId: number, deckId: number, clozeText?: string) =>
  invoke<number>("extract_to_cloze", { input: { highlightId, deckId, clozeText } });

// ---- Tagging (PRD §5.1, §6.10) --------------------------------------------
export const listTags = () => invoke<Tag[]>("list_tags");
export const createTag = (name: string) => invoke<Tag>("create_tag", { name });
export const renameTag = (id: number, name: string) =>
  invoke<void>("rename_tag", { id, name });
export const deleteTag = (id: number) => invoke<void>("delete_tag", { id });
export const attachTag = (input: {
  tagId?: number;
  name?: string;
  entityType: string;
  entityId: number;
}) => invoke<Tag>("attach_tag", { input });
export const detachTag = (tagId: number, entityType: string, entityId: number) =>
  invoke<void>("detach_tag", { tagId, entityType, entityId });
export const tagsForEntity = (entityType: string, entityId: number) =>
  invoke<Tag[]>("tags_for_entity", { entityType, entityId });

// ---- Memory palaces (PRD §6.8 [P3]) ---------------------------------------
export const listPalaces = () => invoke<MemoryPalace[]>("list_palaces");
export const getPalace = (id: number) => invoke<MemoryPalace>("get_palace", { id });
export const createPalace = (input: { name: string; route?: string }) =>
  invoke<MemoryPalace>("create_palace", { input });
export const updatePalace = (
  id: number,
  input: { name?: string; route?: string | null },
) => invoke<MemoryPalace>("update_palace", { id, input });
export const deletePalace = (id: number) => invoke<void>("delete_palace", { id });
export const setPalaceLoci = (
  id: number,
  loci: { locus: string; item?: string | null; cardId?: number | null }[],
) => invoke<MemoryPalace>("set_palace_loci", { id, loci });

// ---- Graph views (PRD §6.2, §6.4) -----------------------------------------
export const noteGraph = () => invoke<Graph>("note_graph");
export const moduleGraph = (trackId?: number | null) =>
  invoke<Graph>("module_graph", { trackId: trackId ?? null });

// ---- Themed reviews → synthesis (PRD §6.5 [P3]) ---------------------------
export const themeWorkspace = (tagId: number) =>
  invoke<ThemeWorkspace>("theme_workspace", { tagId });
export const draftSynthesisNote = (tagId: number) =>
  invoke<Note>("draft_synthesis_note", { tagId });

export interface ResourceInput {
  title: string;
  author?: string;
  edition?: string;
  translator?: string;
  isbn?: string;
  publicDomain?: boolean;
  acquireStatus?: string;
  trackId?: number | null;
  notes?: string;
}

// ---- Log / Train ----------------------------------------------------------
export const listSessionTemplates = () =>
  invoke<SessionTemplate[]>("list_session_templates");
export const createSessionTemplate = (input: TemplateInput) =>
  invoke<SessionTemplate>("create_session_template", { input });
export const updateSessionTemplate = (id: number, input: TemplateInput) =>
  invoke<SessionTemplate>("update_session_template", { id, input });
export const deleteSessionTemplate = (id: number) =>
  invoke<void>("delete_session_template", { id });
export const logSession = (input: SessionInput) => invoke<number>("log_session", { input });
export const getSession = (id: number) => invoke<SessionDetail>("get_session", { id });
export const listSessions = (limit?: number) =>
  invoke<Session[]>("list_sessions", { limit: limit ?? null });
export const previousPerformance = (templateId: number) =>
  invoke<SessionDetail | null>("previous_performance", { templateId });
export const overloadSuggestion = (templateId: number) =>
  invoke<OverloadPlan>("overload_suggestion", { templateId });
export const consolidationMenu = () =>
  invoke<ConsolidationItem[]>("consolidation_menu");

export interface TemplateInput {
  name: string;
  trackId?: number | null;
  moduleId?: number | null;
  domain?: string;
  planJson?: string;
}
export interface EntryInput {
  exerciseOrStep: string;
  metricJson?: string;
}
export interface SessionInput {
  templateId?: number | null;
  moduleId?: number | null;
  unitId?: number | null;
  // Training-cycle plan slot this session fulfils (Impl. Update v1.6).
  cycleSessionId?: number | null;
  date?: string;
  durationMin?: number;
  selfRating?: number;
  note?: string;
  entries: EntryInput[];
}

// ---- Today / Progress -----------------------------------------------------
export const todaySummary = () => invoke<TodaySummary>("today_summary");
export const forwardPlan = () => invoke<ForwardPlan>("forward_plan");
export const progressStats = () => invoke<ProgressStats>("progress_stats");
export const dashboard = () => invoke<Dashboard>("dashboard");

// ---- Data: backup / export / import ---------------------------------------
export const backupNow = () => invoke<BackupReport>("backup_now");
export const listBackups = () => invoke<SnapshotInfo[]>("list_backups");
export const exportNow = () => invoke<string>("export_now");
export const restoreBackup = (snapshotPath: string) =>
  invoke<CurriculumStats>("restore_backup", { snapshotPath });
export const importSeedFromPath = (path: string) =>
  invoke<CurriculumStats>("import_seed_from_path", { path });
// ---- Curriculum file → resource auto-linker -------------------------------
export const scanLibrary = (root: string) => invoke<LinkScan>("scan_library", { root });
export const applyLinks = (links: { resourceId: number; filePath: string }[]) =>
  invoke<number>("apply_links", { links });
export const curriculumSeeded = () => invoke<boolean>("curriculum_seeded");
export const syncSubunitsFromSeed = () =>
  invoke<SubunitSyncReport>("sync_subunits_from_seed");
export const pruneSubunitsFromSeed = (dryRun: boolean) =>
  invoke<SubunitPruneReport>("prune_subunits_from_seed", { dryRun });
// ---- Training cycles (Impl. Update v1.6) -----------------------------------
export const listCycles = () => invoke<CycleBrief[]>("list_cycles");
export const cycleTargetTracks = () => invoke<CycleTarget[]>("cycle_target_tracks");
export const importCycleXlsx = (path: string, trackId: number, startDate: string) =>
  invoke<CycleImportReport>("import_cycle_xlsx", { path, trackId, startDate });
export const deleteCycle = (cycleId: number) =>
  invoke<CycleDeleteReport>("delete_cycle", { cycleId });
export const cycleDetails = (cycleId: number) =>
  invoke<CycleDetails>("cycle_details", { cycleId });
export const exportCycleResults = (cycleId: number) =>
  invoke<string>("export_cycle_results", { cycleId });
// ---- Card packs (additive + idempotent — safe on a live vault) -------------
export const listBundledPacks = () => invoke<BundledPack[]>("list_bundled_packs");
export const importBundledPack = (pack: string) =>
  invoke<PackImportReport>("import_bundled_pack", { pack });
export const importCardPackFromPath = (path: string) =>
  invoke<PackImportReport>("import_card_pack_from_path", { path });
export const restoreTest = () => invoke<RestoreTestResult>("restore_test");
export const recordOffsiteCopy = () => invoke<string>("record_offsite_copy");
export const durabilityStatus = () => invoke<DurabilityStatus>("durability_status");

// ---- Settings / Search ----------------------------------------------------
export const getSettings = () => invoke<Settings>("get_settings");
export const updateSettings = (input: Partial<Settings>) =>
  invoke<Settings>("update_settings", { input });
export const vaultInfo = () => invoke<VaultInfo>("vault_info");
export const search = (query: string, tagId?: number | null) =>
  invoke<SearchHit[]>("search", { query, tagId: tagId ?? null });
