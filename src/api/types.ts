// TypeScript mirrors of the Rust domain DTOs (camelCase, matching serde).

export interface Track {
  id: number;
  name: string;
  description: string | null;
  goal: string | null;
  sortOrder: number;
  archived: boolean;
  // Pacing class (Impl. Update v1.3): 'completion' | 'daily' | 'scheduled'.
  pacing: string | null;
  // Weekday schedule for scheduled-pacing tracks (e.g. "Mon,Wed,Fri"); else null.
  cadence: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface Module {
  id: number;
  trackId: number;
  name: string;
  outcome: string | null;
  sortOrder: number;
  masteryLevel: number;
  status: string;
  progressionJson: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface Unit {
  id: number;
  moduleId: number;
  name: string;
  resourceId: number | null;
  sortOrder: number;
  status: string;
  createdAt: string;
  updatedAt: string;
}

export interface Phase {
  id: number;
  name: string;
  startDate: string | null;
  endDate: string | null;
  sortOrder: number;
  moduleIds: number[];
}

export interface Resource {
  id: number;
  title: string;
  author: string | null;
  edition: string | null;
  translator: string | null;
  isbn: string | null;
  publicDomain: boolean;
  acquireStatus: string;
  filePath: string | null;
  trackId: number | null;
  notes: string | null;
  resurfaceEveryDays: number | null;
  readLocator: string | null;
  readPercent: number | null;
  readAt: string | null;
  sortOrder: number;
  createdAt: string;
  updatedAt: string;
}

export interface ModuleBrief {
  id: number;
  name: string;
  trackId: number;
  trackName: string;
  status: string;
  masteryLevel: number;
}

// One checkable division of a work (Impl. Update v1.4): a book/chapter/section.
export interface Subunit {
  id: number;
  unitId: number;
  name: string;
  sortOrder: number;
  kind: string | null;
  status: string; // "planned" | "done"
  doneAt: string | null;
}

export interface UnitNode {
  unit: Unit;
  subunits: Subunit[];
}

export interface ModuleNode {
  module: Module;
  units: UnitNode[];
  prereqIds: number[];
}

export interface TrackTree {
  track: Track;
  modules: ModuleNode[];
}

export interface CurriculumStats {
  tracks: number;
  modules: number;
  units: number;
  resources: number;
  phases: number;
  cards: number;
  decks: number;
}

// ---- Card packs (Impl. Update v1.5) ----------------------------------------

export interface BundledPack {
  pack: string;
  deckName: string;
  cards: number;
  fileName: string;
}

export interface PackImportReport {
  pack: string;
  deckId: number;
  deckName: string;
  inserted: number;
  updated: number;
  unchanged: number;
  total: number;
}

// Additive sub-unit backfill from the bundled seed (Impl. Update v1.5, CR-8).
export interface SubunitSyncReport {
  unitsMatched: number;
  inserted: number;
  alreadyPresent: number;
}

// Removal of chapter rows the bundled seed no longer lists (a dry run reports
// the same numbers without changing anything).
export interface SubunitPruneReport {
  unitsChanged: number;
  removed: number;
  removedDone: number;
  renamed: number;
  unitsCompleted: number;
}

// ---- Training cycles (Impl. Update v1.6) -----------------------------------

export interface CycleBrief {
  id: number;
  moduleId: number;
  trackId: number;
  trackName: string;
  name: string;
  weeks: number;
  startDate: string | null;
  totalSlots: number;
  loggedSlots: number;
}

export interface CycleImportReport {
  cycleId: number;
  moduleId: number;
  name: string;
  weeks: number;
  slots: number;
  sessionsImported: number;
  resumeLabel: string | null;
}

export interface CycleTarget {
  trackId: number;
  trackName: string;
}

export interface CycleDeleteReport {
  name: string;
  deletedSessions: number;
  keptSessions: number;
}

export interface CycleWeekProgress {
  week: number;
  logged: number;
  total: number;
}

export interface CycleDetails {
  name: string;
  startDate: string | null;
  notes: string;
  weeks: CycleWeekProgress[];
}

export interface Note {
  id: number;
  title: string | null;
  filePath: string;
  noteType: string;
  createdAt: string;
  updatedAt: string;
}

export interface Link {
  id: number;
  fromNoteId: number;
  toEntityType: string;
  toEntityId: number;
  linkType: string | null;
}

export interface Backlink {
  noteId: number;
  title: string | null;
}

export interface NoteDetail {
  note: Note;
  body: string;
  outgoing: Link[];
  backlinks: Backlink[];
}

export interface Deck {
  id: number;
  name: string;
  trackId: number | null;
  moduleId: number | null;
  newPerDay: number | null;
}

export interface ReviewCard {
  id: number;
  deckId: number;
  deckName: string;
  cardType: string;
  front: string | null;
  back: string | null;
  clozeText: string | null;
  // 1-based {{blank}} this card occludes (v1.7 CR-2); null = occlude all.
  clozeIndex: number | null;
  // Structured-answer spec JSON (v1.7 CR-4); null = plain flip card.
  answerJson: string | null;
  // User-authored memory hook (v1.7 CR-9), surfaced after lapses.
  mnemonic: string | null;
  state: number;
}

// Outcome of applying a chapter tag-mapping file (v1.7 CR-8).
export interface TagMapReport {
  lines: number;
  applied: number;
  missing: number;
}

// ---- Structured answers (v1.7 CR-4) ----------------------------------------
// Dimensions are pack DATA (PRD §11.1): Greek ships TVMPN, Hebrew ships
// stem/conjugation — no code change per language.

export interface AnswerDimension {
  name: string;
  options: string[];
}

export type AnswerSpec =
  | { kind: "choices"; dimensions: AnswerDimension[]; correct: string[] }
  | { kind: "typed"; accept: string[]; normalize?: "exact" | "casefold" | "strip-diacritics" };

// Parse a card's answerJson defensively — anything malformed degrades to a
// flip card. The Rust importer validates on the way in, but the render path
// must not trust that (hand-edited rows, future importer changes).
export function parseAnswerSpec(json: string | null): AnswerSpec | null {
  if (!json) return null;
  const isStr = (x: unknown): x is string => typeof x === "string" && x.length > 0;
  try {
    const v = JSON.parse(json);
    if (
      v?.kind === "choices" &&
      Array.isArray(v.dimensions) &&
      Array.isArray(v.correct) &&
      v.dimensions.length > 0 &&
      v.correct.length === v.dimensions.length &&
      v.dimensions.every(
        (d: unknown) =>
          isStr((d as AnswerDimension)?.name) &&
          Array.isArray((d as AnswerDimension)?.options) &&
          (d as AnswerDimension).options.every(isStr),
      ) &&
      v.correct.every(isStr)
    ) {
      return v as AnswerSpec;
    }
    if (v?.kind === "typed" && Array.isArray(v.accept) && v.accept.length > 0 && v.accept.every(isStr)) {
      return v as AnswerSpec;
    }
  } catch {
    // fall through
  }
  return null;
}

// Result of grading (v1.7 CR-1): true when this grade auto-suspended a leech.
export interface GradeOutcome {
  leech: boolean;
}

export interface LeechCard {
  id: number;
  deckId: number;
  deckName: string;
  front: string | null;
  clozeText: string | null;
  // Which blank of a multi-blank cloze this sibling occludes (null = n/a).
  clozeIndex: number | null;
  lapses: number;
  reps: number;
}

export interface GradePreview {
  rating: number;
  intervalDays: number;
  due: string;
}

export interface ReviewQueue {
  dueCount: number;
  newCount: number;
  learningCount: number;
  estimatedMinutes: number;
}

export interface Highlight {
  id: number;
  resourceId: number;
  location: string | null;
  quote: string;
  note: string | null;
  cardId: number | null;
  processed: boolean;
  createdAt: string;
}

export interface SessionTemplate {
  id: number;
  name: string;
  trackId: number | null;
  moduleId: number | null;
  domain: string;
  planJson: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface Session {
  id: number;
  templateId: number | null;
  moduleId: number | null;
  unitId: number | null;
  date: string;
  durationMin: number | null;
  selfRating: number | null;
  note: string | null;
  createdAt: string;
}

export interface SetEntry {
  id: number;
  sessionId: number;
  exerciseOrStep: string;
  metricJson: string | null;
  sortOrder: number;
}

export interface SessionDetail {
  session: Session;
  templateName: string | null;
  entries: SetEntry[];
}

export interface TodaySession {
  templateId: number;
  name: string;
  domain: string;
  trackName: string | null;
}

export interface NextStep {
  kind: string;
  label: string;
  trackName: string;
  trackId: number;
  moduleId: number | null;
  unitId: number | null;
}

export interface TodaySummary {
  dueCount: number;
  newAvailable: number;
  estimatedMinutes: number;
  streakDays: number;
  consistencyRate: number;
  reviewsToday: number;
  sessionsToday: number;
  suggestedSessions: TodaySession[];
  nextStep: NextStep | null;
  daysSinceActive: number;
  catchUp: boolean;
}

// ---- Path & cadence forward engine (PRD v1.2 §6.1, §6.2.2, §6.6) ----------

export interface GeneratedStep {
  exerciseOrStep: string;
  target: string | null;
  metricJson: string | null;
  note: string | null;
  // Set when the step prescribes reading a unit (grammar chapter / workbook):
  // Today offers Read and Done directly on the step row.
  resourceId: number | null;
  resourceFilePath: string | null;
  subunitId: number | null;
}

// Live deck counts behind a vocab_batch step (Impl. Update v1.5, CR-6).
export interface DeckSnapshot {
  deckId: number;
  total: number;
  due: number;
  newAvailable: number;
}

export interface GeneratedSession {
  kind: string; // linear_progression | periodized | vocab_batch | training_cycle | cycle_complete
  title: string;
  steps: GeneratedStep[];
  note: string | null;
  // Present only for vocab_batch; null when the module has no deck.
  deck: DeckSnapshot | null;
  // Present only for training_cycle: the plan slot this session fulfils.
  cycleSessionId: number | null;
}

export interface ForwardItem {
  trackId: number;
  trackName: string;
  pacing: string; // "completion" | "daily" | "scheduled"
  moduleId: number | null;
  moduleName: string | null;
  nextUnitId: number | null;
  nextUnitLabel: string | null;
  // Sub-unit grain (Impl. Update v1.4): the next incomplete division + progress.
  nextSubunitId: number | null;
  nextSubunitLabel: string | null;
  subunitDone: number;
  subunitTotal: number; // 0 = whole-work unit
  // The current unit's backing resource, for opening the in-app reader from Today.
  resourceId: number | null;
  resourceFilePath: string | null;
  templateId: number | null;
  generated: GeneratedSession | null;
  doneToday: boolean;
}

export interface QueuedTrack {
  trackId: number;
  trackName: string;
  moduleName: string | null;
  nextUnitLabel: string | null;
}

export interface ReconcileOutcome {
  activated: number[];
  deactivated: number[];
  activeAfter: number;
  cap: number;
}

export interface ForwardPlan {
  date: string;
  weekday: string;
  scheduled: ForwardItem[];
  queued: QueuedTrack[];
  allDone: boolean;
}

export interface StateCount {
  state: number;
  count: number;
}

export interface HeatDay {
  date: string;
  count: number;
}

export interface ProgressStats {
  totalReviews: number;
  reviewsToday: number;
  retentionRate: number;
  cardsTotal: number;
  cardsByState: StateCount[];
  sessionsTotal: number;
  sessionsThisWeek: number;
  heatmap: HeatDay[];
  // Due cards per day, next 30 days; overdue lumped into today (v1.7 CR-3).
  forecast: HeatDay[];
}

export interface SearchHit {
  entityType: string;
  entityId: number;
  title: string;
  snippet: string;
}

// ---- Image-occlusion cards (PRD §6.3 [P2]) --------------------------------

export interface OcclusionRegion {
  x: number;
  y: number;
  w: number;
  h: number;
  label: string | null;
}

export interface OcclusionCard {
  cardId: number;
  imageDataUrl: string;
  regions: OcclusionRegion[];
  label: string | null;
}

export interface OcclusionBrief {
  cardId: number;
  deckId: number;
  deckName: string;
  label: string | null;
  regionCount: number;
  createdAt: string;
}

// ---- Durability discipline (PRD §6.9, §9.5, §11.5) ------------------------

export interface RestoreTestResult {
  snapshotName: string;
  snapshotTier: string;
  snapshotCreatedAt: string;
  integrityOk: boolean;
  tracks: number;
  cards: number;
  notes: number;
  testedAt: string;
}

export interface DurabilityStatus {
  lastRestoreTestAt: string | null;
  daysSinceRestoreTest: number | null;
  restoreTestDue: boolean;
  lastOffsiteCopyAt: string | null;
  daysSinceOffsite: number | null;
  offsiteDue: boolean;
  snapshotCount: number;
  latestSnapshotAt: string | null;
  promptAfterDays: number;
}

export interface Settings {
  requestRetention: number;
  maximumInterval: number;
  newCardsPerDay: number;
  reviewTimeboxMin: number;
  interleaveReviews: boolean;
  leechLapseThreshold: number;
  ladderUnlockStability: number;
}

export interface VaultInfo {
  path: string;
  hasDb: boolean;
}

export interface SnapshotInfo {
  tier: string;
  name: string;
  path: string;
  createdAt: string;
  sizeBytes: number;
}

export interface BackupReport {
  created: SnapshotInfo[];
  dailyKept: number;
  weeklyKept: number;
  monthlyKept: number;
}

// ---- Mastery (computed Dreyfus tiers; PRD §6.2.1) -------------------------

export interface MasterySignals {
  unitsTotal: number;
  unitsDone: number;
  unitsStarted: number;
  cardsTotal: number;
  cardsInReview: number;
  medianStabilityDays: number;
  medianRetrievability: number;
  sessionsLogged: number;
  hasSynthesis: boolean;
  isPhysical: boolean;
  physicalGainRatio: number;
}

export interface MasteryAssessment {
  moduleId: number;
  storedTier: number;
  computedTier: number;
  tierName: string;
  rule: string;
  nextHint: string;
  signals: MasterySignals;
}

// ---- Cross-entity context from a Module (PRD §6.10) -----------------------

export interface ContextResource {
  id: number;
  title: string;
  acquireStatus: string;
}

export interface ContextNote {
  id: number;
  title: string | null;
  noteType: string;
}

export interface ContextSession {
  id: number;
  date: string;
  note: string | null;
  selfRating: number | null;
}

export interface ContextCard {
  id: number;
  front: string | null;
  state: number;
  due: string;
}

export interface ModuleContext {
  module: Module;
  resources: ContextResource[];
  notes: ContextNote[];
  sessions: ContextSession[];
  cards: ContextCard[];
}

// ---- Library resurfacing (PRD §6.5) ---------------------------------------

export interface ResurfacedHighlight {
  highlight: Highlight;
  resourceTitle: string;
}

// ---- Dashboard (cross-domain; PRD §6.7) -----------------------------------

export interface TrackTile {
  trackId: number;
  trackName: string;
  modulesTotal: number;
  modulesActive: number;
  modulesDone: number;
  avgMastery: number;
  cardsTotal: number;
  cardsMature: number;
  dueCount: number;
  sessionsTotal: number;
}

export interface SeriesPoint {
  date: string;
  value: number;
}

export interface ProgressionSeries {
  cardsMastered: SeriesPoint[];
  accuracyTrend: SeriesPoint[];
  estOneRm: SeriesPoint[];
}

export interface Dashboard {
  tiles: TrackTile[];
  series: ProgressionSeries;
}

// ---- Periodization / progressive overload (PRD §6.6) ----------------------

export interface OverloadSuggestion {
  exercise: string;
  previous: string;
  suggestion: string;
}

export interface OverloadPlan {
  templateName: string | null;
  lastDate: string | null;
  deload: boolean;
  suggestions: OverloadSuggestion[];
}

export interface ConsolidationItem {
  kind: string; // "deck" | "unit"
  id: number;
  title: string;
  context: string | null;
  moduleId: number | null;
}

// ---- Curriculum file → resource auto-linker -------------------------------

export interface LinkProposal {
  resourceId: number;
  resourceTitle: string;
  trackName: string | null;
  filePath: string;
  format: string;
  method: string; // isbn | title+author | title
  score: number;
  alreadyLinked: boolean;
}

export interface LinkScan {
  root: string;
  proposals: LinkProposal[];
  unmatchedResources: number;
  filesScanned: number;
  filesUnused: number;
}

// ---- Tagging (PRD §5.1, §6.10) --------------------------------------------

export interface Tag {
  id: number;
  name: string;
  usageCount: number;
}

// ---- Incremental reading (PRD §6.5 [P3]) ----------------------------------

export interface ReadingExtract {
  id: number;
  resourceId: number;
  resourceTitle: string;
  quote: string;
  note: string | null;
  location: string | null;
  priority: number;
  cardId: number | null;
  processed: boolean;
  createdAt: string;
}

export interface ReadingSource {
  resourceId: number;
  title: string;
  author: string | null;
  hasText: boolean;
  extractsTotal: number;
  extractsPending: number;
}

// ---- Memory palaces (PRD §6.8 [P3]) ---------------------------------------

export interface PalaceLocus {
  index: number;
  locus: string;
  item: string | null;
  cardId: number | null;
  cardState: number | null;
  due: string | null;
}

export interface MemoryPalace {
  id: number;
  name: string;
  route: string | null;
  deckId: number | null;
  loci: PalaceLocus[];
  dueCount: number;
  createdAt: string;
}

// ---- Graph views (PRD §6.2, §6.4) -----------------------------------------

export interface GraphNode {
  id: number;
  label: string;
  group: string;
  layer: number;
  status: string;
}

export interface GraphEdge {
  from: number;
  to: number;
  kind: string;
}

export interface Graph {
  nodes: GraphNode[];
  edges: GraphEdge[];
}

// ---- Themed reviews → synthesis (PRD §6.5 [P3], §11(4)) -------------------

export interface ThemeFragment {
  entityType: string;
  entityId: number;
  title: string;
  body: string;
  source: string | null;
}

export interface ThemeWorkspace {
  tag: Tag;
  notes: ThemeFragment[];
  highlights: ThemeFragment[];
  cards: ThemeFragment[];
  resources: ThemeFragment[];
}

// Rating + card-state helpers shared across screens.
export const RATING = { Again: 1, Hard: 2, Good: 3, Easy: 4 } as const;
export const RATING_LABEL: Record<number, string> = {
  1: "Again",
  2: "Hard",
  3: "Good",
  4: "Easy",
};
export const STATE_LABEL: Record<number, string> = {
  0: "New",
  1: "Learning",
  2: "Review",
  3: "Relearning",
};

// Dreyfus mastery tiers (PRD §6.2.1).
export const MASTERY_TIERS = [
  "Novice",
  "Advanced Beginner",
  "Competent",
  "Proficient",
  "Expert",
  "Master",
] as const;
