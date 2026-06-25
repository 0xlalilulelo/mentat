// TypeScript mirrors of the Rust domain DTOs (camelCase, matching serde).

export interface Track {
  id: number;
  name: string;
  description: string | null;
  goal: string | null;
  sortOrder: number;
  archived: boolean;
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
  sortOrder: number;
  createdAt: string;
  updatedAt: string;
}

export interface ModuleNode {
  module: Module;
  units: Unit[];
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
  state: number;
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
}

export interface SearchHit {
  entityType: string;
  entityId: number;
  title: string;
  snippet: string;
}

export interface Settings {
  requestRetention: number;
  maximumInterval: number;
  newCardsPerDay: number;
  reviewTimeboxMin: number;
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
