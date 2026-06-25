// Typed wrappers over Tauri's `invoke`. Tauri v2 maps camelCase JS arg keys to
// snake_case Rust parameters automatically, so we pass camelCase here.
import { invoke } from "@tauri-apps/api/core";
import type {
  BackupReport,
  CurriculumStats,
  Dashboard,
  Deck,
  GradePreview,
  Highlight,
  MasteryAssessment,
  Module,
  ModuleBrief,
  ModuleContext,
  NoteDetail,
  Note,
  OverloadPlan,
  Phase,
  ProgressStats,
  Resource,
  ResurfacedHighlight,
  ReviewCard,
  ReviewQueue,
  SearchHit,
  Session,
  SessionDetail,
  SessionTemplate,
  Settings,
  SnapshotInfo,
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
export const reviewQueue = () => invoke<ReviewQueue>("review_queue");
export const nextReviewCard = () => invoke<ReviewCard | null>("next_review_card");
export const previewCard = (cardId: number) =>
  invoke<GradePreview[]>("preview_card", { cardId });
export const gradeCard = (cardId: number, rating: number, durationMs?: number) =>
  invoke<void>("grade_card", { input: { cardId, rating, durationMs } });
export const createCard = (input: {
  deckId: number;
  cardType?: string;
  front?: string;
  back?: string;
  clozeText?: string;
}) => invoke<number>("create_card", { input });
export const suspendCard = (cardId: number, suspended: boolean) =>
  invoke<void>("suspend_card", { cardId, suspended });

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
  date?: string;
  durationMin?: number;
  selfRating?: number;
  note?: string;
  entries: EntryInput[];
}

// ---- Today / Progress -----------------------------------------------------
export const todaySummary = () => invoke<TodaySummary>("today_summary");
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
export const curriculumSeeded = () => invoke<boolean>("curriculum_seeded");

// ---- Settings / Search ----------------------------------------------------
export const getSettings = () => invoke<Settings>("get_settings");
export const updateSettings = (input: Partial<Settings>) =>
  invoke<Settings>("update_settings", { input });
export const vaultInfo = () => invoke<VaultInfo>("vault_info");
export const search = (query: string) => invoke<SearchHit[]>("search", { query });
