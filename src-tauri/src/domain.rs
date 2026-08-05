//! Read-model DTOs returned across the Tauri boundary. Field names are emitted
//! in camelCase so the TypeScript frontend consumes them idiomatically.
//!
//! These are plain serializable structs — the persistence layer maps rows into
//! them by hand. Command *input* structs live next to their command handlers.

#![allow(clippy::struct_excessive_bools)]

use serde::{Deserialize, Serialize};

macro_rules! dto {
    ($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident : $t:ty),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($(#[$fm])* pub $f : $t),* }
    };
}

// ---- Planning & structure -------------------------------------------------

dto!(Track {
    id: i64,
    name: String,
    description: Option<String>,
    goal: Option<String>,
    sort_order: i64,
    archived: bool,
    // Pacing class (Impl. Update v1.3): 'completion' | 'daily' | 'scheduled'.
    // None falls back to completion. Replaces the retired frequency cadence.
    pacing: Option<String>,
    // For 'scheduled' tracks, the weekday list (e.g. "Mon,Wed,Fri"); else None.
    // (Conceptually schedule_days; the column is reused to avoid a live rename.)
    cadence: Option<String>,
    created_at: String,
    updated_at: String,
});

dto!(Module {
    id: i64,
    track_id: i64,
    name: String,
    outcome: Option<String>,
    sort_order: i64,
    mastery_level: i64,
    status: String,
    progression_json: Option<String>, // session-generator rule (PRD v1.2 §6.6); None = advance to next Unit
    created_at: String,
    updated_at: String,
});

dto!(Unit {
    id: i64,
    module_id: i64,
    name: String,
    resource_id: Option<i64>,
    sort_order: i64,
    status: String,
    created_at: String,
    updated_at: String,
});

dto!(Phase {
    id: i64,
    name: String,
    start_date: Option<String>,
    end_date: Option<String>,
    sort_order: i64,
    module_ids: Vec<i64>,
});

dto!(Resource {
    id: i64,
    title: String,
    author: Option<String>,
    edition: Option<String>,
    translator: Option<String>,
    isbn: Option<String>,
    public_domain: bool,
    acquire_status: String,
    file_path: Option<String>,
    track_id: Option<i64>,
    notes: Option<String>,
    resurface_every_days: Option<i64>, // per-source resurfacing cadence (PRD §6.5)
    read_locator: Option<String>,      // last reading position (EPUB CFI); null = unread
    read_percent: Option<f64>,         // 0–100 through the book
    read_at: Option<String>,           // last-read timestamp
    sort_order: i64,
    created_at: String,
    updated_at: String,
});

// Flat module listing with its track name — for the Phase editor's membership
// picker and for resolving module ids to labels (PRD §6.2).
dto!(ModuleBrief {
    id: i64,
    name: String,
    track_id: i64,
    track_name: String,
    status: String,
    mastery_level: i64,
});

// One checkable division of a work (Impl. Update v1.4): a book/chapter/section.
// Status is 'planned' | 'done' only — the *current* sub-unit is the first
// not-done by sort_order. `done_at` is set when checked off.
dto!(Subunit {
    id: i64,
    unit_id: i64,
    name: String,
    sort_order: i64,
    kind: Option<String>,
    status: String,
    done_at: Option<String>,
});

// A unit with its ordered sub-units (empty when the work is tracked whole).
dto!(UnitNode {
    unit: Unit,
    subunits: Vec<Subunit>,
});

// Composite views for the Curriculum/Map screen.
dto!(ModuleNode {
    module: Module,
    units: Vec<UnitNode>,
    prereq_ids: Vec<i64>,
});

dto!(TrackTree {
    track: Track,
    modules: Vec<ModuleNode>,
});

dto!(CurriculumStats {
    tracks: i64,
    modules: i64,
    units: i64,
    resources: i64,
    phases: i64,
    cards: i64,
    decks: i64,
});

// ---- Mastery (computed Dreyfus tiers; PRD §6.2.1) -------------------------

// The signals the advancement rule is computed from — surfaced so the UI can
// explain *why* a module sits at its tier and what would advance it.
dto!(MasterySignals {
    units_total: i64,
    units_done: i64,
    units_started: i64,
    cards_total: i64,
    cards_in_review: i64,
    median_stability_days: f64,
    median_retrievability: f64,
    sessions_logged: i64,
    has_synthesis: bool,
    is_physical: bool,
    physical_gain_ratio: f64, // latest vs earliest estimated 1RM; 1.0 = flat/none
});

dto!(MasteryAssessment {
    module_id: i64,
    stored_tier: i64,   // the persisted mastery_level (may be a manual override)
    computed_tier: i64, // the tier the rule currently supports
    tier_name: String,
    rule: String,      // the basis for the computed tier
    next_hint: String, // what would advance it
    signals: MasterySignals,
});

// ---- Cross-entity context from a Module (PRD §6.10) -----------------------

dto!(ContextResource {
    id: i64,
    title: String,
    acquire_status: String,
});

dto!(ContextNote {
    id: i64,
    title: Option<String>,
    note_type: String,
});

dto!(ContextSession {
    id: i64,
    date: String,
    note: Option<String>,
    self_rating: Option<i64>,
});

dto!(ContextCard {
    id: i64,
    front: Option<String>,
    state: i64,
    due: String,
});

dto!(ModuleContext {
    module: Module,
    resources: Vec<ContextResource>,
    notes: Vec<ContextNote>,
    sessions: Vec<ContextSession>,
    cards: Vec<ContextCard>,
});

// ---- Knowledge ------------------------------------------------------------

dto!(Note {
    id: i64,
    title: Option<String>,
    file_path: String,
    note_type: String,
    created_at: String,
    updated_at: String,
});

dto!(Link {
    id: i64,
    from_note_id: i64,
    to_entity_type: String,
    to_entity_id: i64,
    link_type: Option<String>,
});

dto!(Backlink {
    note_id: i64,
    title: Option<String>,
});

dto!(NoteDetail {
    note: Note,
    body: String,
    outgoing: Vec<Link>,
    backlinks: Vec<Backlink>,
});

// ---- Review ---------------------------------------------------------------

dto!(Deck {
    id: i64,
    name: String,
    track_id: Option<i64>,
    module_id: Option<i64>,
    new_per_day: Option<i64>,
});

// A single card presented in a review session. `cloze_index` (v1.7 CR-2) is
// the 1-based {{blank}} this card occludes; NULL = occlude every blank (legacy).
// `answer_json` (v1.7 CR-4) is the structured-answer spec, verbatim from the
// pack; the frontend parses and renders it (pickers / typed input).
dto!(ReviewCard {
    id: i64,
    deck_id: i64,
    deck_name: String,
    card_type: String,
    front: Option<String>,
    back: Option<String>,
    cloze_text: Option<String>,
    cloze_index: Option<i64>,
    answer_json: Option<String>,
    // User-authored memory hook (v1.7 CR-9), surfaced after lapses.
    mnemonic: Option<String>,
    state: i64,
});

// Result of grading a card (v1.7 CR-1): whether this grade tripped the leech
// threshold and auto-suspended the card, so the UI can say so.
dto!(GradeOutcome {
    leech: bool,
});

// Outcome of applying a chapter tag-mapping file (v1.7 CR-8).
dto!(TagMapReport {
    lines: i64,   // data lines parsed
    applied: i64, // cards that gained a tag
    missing: i64, // keys with no matching card
});

// A leech-suspended card, for the Settings management list (v1.7 CR-1).
// `cloze_index` distinguishes leeched siblings of one multi-blank cloze.
dto!(LeechCard {
    id: i64,
    deck_id: i64,
    deck_name: String,
    front: Option<String>,
    cloze_text: Option<String>,
    cloze_index: Option<i64>,
    lapses: i64,
    reps: i64,
});

// Interval preview shown on each of the four grade buttons.
dto!(GradePreview {
    rating: i64,
    interval_days: i64,
    due: String,
});

dto!(ReviewQueue {
    due_count: i64,
    new_count: i64,
    learning_count: i64,
    estimated_minutes: i64,
});

// ---- Image-occlusion cards (PRD §6.3 [P2]) --------------------------------

// One masked rectangle over the source image, in normalized [0,1] coordinates
// so rendering is resolution-independent. Doubles as the create-card input.
dto!(OcclusionRegion {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    label: Option<String>,
});

// Everything the Review screen needs to render an occlusion card: the source
// image inlined as a `data:` URL (CSP already allows `img-src data:`) plus the
// ordered regions to mask on the front and reveal on the back.
dto!(OcclusionCard {
    card_id: i64,
    image_data_url: String,
    regions: Vec<OcclusionRegion>,
    label: Option<String>,
});

// A row in the occlusion-card manager (Library → Occlusion): enough to list and
// delete without loading the image.
dto!(OcclusionBrief {
    card_id: i64,
    deck_id: i64,
    deck_name: String,
    label: Option<String>,
    region_count: i64,
    created_at: String,
});

// ---- Library --------------------------------------------------------------

dto!(Highlight {
    id: i64,
    resource_id: i64,
    location: Option<String>,
    quote: String,
    note: Option<String>,
    card_id: Option<i64>,
    processed: bool,
    created_at: String,
});

// A highlight chosen for daily resurfacing, with its source title (PRD §6.5).
dto!(ResurfacedHighlight {
    highlight: Highlight,
    resource_title: String,
});

// ---- Logging --------------------------------------------------------------

dto!(SessionTemplate {
    id: i64,
    name: String,
    track_id: Option<i64>,
    module_id: Option<i64>,
    domain: String,
    plan_json: Option<String>,
    created_at: String,
    updated_at: String,
});

dto!(Session {
    id: i64,
    template_id: Option<i64>,
    module_id: Option<i64>,
    unit_id: Option<i64>,
    date: String,
    duration_min: Option<i64>,
    self_rating: Option<i64>,
    note: Option<String>,
    created_at: String,
});

dto!(SetEntry {
    id: i64,
    session_id: i64,
    exercise_or_step: String,
    metric_json: Option<String>,
    sort_order: i64,
});

dto!(SessionDetail {
    session: Session,
    template_name: Option<String>,
    entries: Vec<SetEntry>,
});

// ---- Today (computed Guide surface) ---------------------------------------

dto!(TodaySession {
    template_id: i64,
    name: String,
    domain: String,
    track_name: Option<String>,
});

dto!(NextStep {
    kind: String,         // "unit" | "module"
    label: String,
    track_name: String,
    track_id: i64,
    module_id: Option<i64>,
    unit_id: Option<i64>,
});

dto!(TodaySummary {
    due_count: i64,
    new_available: i64,
    estimated_minutes: i64,
    streak_days: i64,
    consistency_rate: f64,  // fraction of last 30 days with any activity
    reviews_today: i64,
    sessions_today: i64,
    suggested_sessions: Vec<TodaySession>,
    next_step: Option<NextStep>,
    days_since_active: i64, // full days since the last review/session (0 = today)
    catch_up: bool,         // returning after a >2-day gap with a backlog (PRD §6.3)
});

// ---- Progress -------------------------------------------------------------

dto!(StateCount {
    state: i64,
    count: i64,
});

dto!(HeatDay {
    date: String,
    count: i64,
});

dto!(ProgressStats {
    total_reviews: i64,
    reviews_today: i64,
    retention_rate: f64,    // share of non-Again ratings over the window
    cards_total: i64,
    cards_by_state: Vec<StateCount>,
    sessions_total: i64,
    sessions_this_week: i64,
    heatmap: Vec<HeatDay>,
    // Review forecast (v1.7 CR-3): due cards per day, next 30 days; anything
    // overdue is lumped into today.
    forecast: Vec<HeatDay>,
});

dto!(SearchHit {
    entity_type: String, // note | resource | card
    entity_id: i64,
    title: String,
    snippet: String,
});

// ---- Durability discipline (PRD §6.9, §9.5, §11.5) ------------------------

// The outcome of a tested restore: which snapshot was exercised and whether its
// DB opens cleanly and passes an integrity check. "A backup you can't restore
// isn't a backup" — this is the evidence for §11.5.
dto!(RestoreTestResult {
    snapshot_name: String,
    snapshot_tier: String,
    snapshot_created_at: String,
    integrity_ok: bool,
    tracks: i64,
    cards: i64,
    notes: i64,
    tested_at: String,
});

// The 3-2-1 durability dashboard: when the restore path was last proven and when
// the off-site copy was last refreshed, with "due" flags driving a periodic nudge.
dto!(DurabilityStatus {
    last_restore_test_at: Option<String>,
    days_since_restore_test: Option<i64>,
    restore_test_due: bool, // never tested, or older than the prompt window
    last_offsite_copy_at: Option<String>,
    days_since_offsite: Option<i64>,
    offsite_due: bool,
    snapshot_count: i64,
    latest_snapshot_at: Option<String>,
    prompt_after_days: i64, // the cadence the "due" flags use
});

// ---- Dashboard (cross-domain; PRD §6.7) -----------------------------------

// One per-Track tile, drillable into detail on the Progress screen.
dto!(TrackTile {
    track_id: i64,
    track_name: String,
    modules_total: i64,
    modules_active: i64,
    modules_done: i64,
    avg_mastery: f64, // mean stored mastery_level across the track's modules
    cards_total: i64,
    cards_mature: i64, // review-state cards with stability past the mature mark
    due_count: i64,
    sessions_total: i64,
});

dto!(SeriesPoint {
    date: String,
    value: f64,
});

// The three progression line charts (PRD §6.7).
dto!(ProgressionSeries {
    cards_mastered: Vec<SeriesPoint>,  // cumulative mature-card corpus by intro date
    accuracy_trend: Vec<SeriesPoint>,  // weekly retention on mature cards
    est_one_rm: Vec<SeriesPoint>,      // best estimated 1RM per active day
});

dto!(Dashboard {
    tiles: Vec<TrackTile>,
    series: ProgressionSeries,
});

// ---- Path & cadence forward engine (PRD v1.2 §6.1, §6.2.2, §6.6) ----------

// One step of a generated session (a lift to load, or a study instruction).
// `metric_json` pre-fills the logger; `target` is the human-readable bar.
dto!(GeneratedStep {
    exercise_or_step: String,
    target: Option<String>,
    metric_json: Option<String>,
    note: Option<String>,
    // Reading affordances (v1.5 follow-up): when a step prescribes a unit
    // backed by a book (the vocab step's grammar chapter / paired exercises),
    // these let Today offer Read (in-app reader) and Done (check the chapter)
    // directly on the step row. None for lift/free-text steps.
    resource_id: Option<i64>,
    resource_file_path: Option<String>,
    subunit_id: Option<i64>,
});

// Live counts for the deck behind a vocab_batch step (Impl. Update v1.5, CR-6),
// so Today can show real numbers and one-tap into a deck-scoped review. `total`
// of 0 means the deck exists but is empty (→ the "import a pack" call-to-action).
dto!(DeckSnapshot {
    deck_id: i64,
    total: i64,         // all non-suspended cards in the deck
    due: i64,           // schedulable now (state != new, due <= now)
    new_available: i64, // today's remaining new-card allowance for this deck
});

// A session synthesized from a module's progression rule, handed to the logger.
dto!(GeneratedSession {
    kind: String, // linear_progression | periodized | vocab_batch | training_cycle | cycle_complete
    title: String,
    steps: Vec<GeneratedStep>,
    note: Option<String>,
    // Present only for vocab_batch (Impl. Update v1.5, CR-6). None when the
    // module has no deck at all (→ same call-to-action as an empty deck).
    deck: Option<DeckSnapshot>,
    // Present only for training_cycle (Impl. Update v1.6): the plan slot this
    // session fulfils — Train stamps it on log so cycle progress advances.
    cycle_session_id: Option<i64>,
});

// One track's forward step for today: either a generated session or the next
// prescribed Unit (when the module has no progression rule). In the completion-
// driven model (Impl. Update v1.3) `pacing` says which source it came from and
// `done_today` flags a daily/scheduled item already completed today.
dto!(ForwardItem {
    track_id: i64,
    track_name: String,
    pacing: String, // "completion" | "daily" | "scheduled"
    module_id: Option<i64>,
    module_name: Option<String>,
    next_unit_id: Option<i64>,
    next_unit_label: Option<String>,
    // Sub-unit grain (Impl. Update v1.4, CR-4): when the current unit has
    // sub-units, the day's step is its next incomplete division.
    next_subunit_id: Option<i64>,
    next_subunit_label: Option<String>, // the division name, e.g. "Book VI"
    subunit_done: i64,                   // checked-off divisions of the current unit
    subunit_total: i64,                  // total divisions (0 = whole-work unit)
    // The current unit's backing resource, so Today can open the in-app reader
    // (or offer to link a missing file). None for practice/generated steps.
    resource_id: Option<i64>,
    resource_file_path: Option<String>,
    template_id: Option<i64>, // a routine to log a generated session against, if one exists
    generated: Option<GeneratedSession>,
    done_today: bool, // daily/scheduled item already completed today
});

// One queued completion-paced track waiting for a free active slot — the "next
// up" preview shown beneath today's active steps.
dto!(QueuedTrack {
    track_id: i64,
    track_name: String,
    module_name: Option<String>,
    next_unit_label: Option<String>,
});

// The day's forward plan (Impl. Update v1.3, CR-6): the active completion steps,
// today's daily items, and any scheduled workout — plus the queued next-up
// tracks. The due-review batch and streak still come from `today_summary`.
dto!(ForwardPlan {
    date: String,
    weekday: String,
    scheduled: Vec<ForwardItem>,
    queued: Vec<QueuedTrack>,
    all_done: bool, // every surfaced item is complete → the "done for today" state
});

// ---- Periodization / progressive overload (PRD §6.6) ----------------------

dto!(OverloadSuggestion {
    exercise: String,
    previous: String,   // the previous metric, as text
    suggestion: String, // the gentle next target
});

dto!(OverloadPlan {
    template_name: Option<String>,
    last_date: Option<String>,
    deload: bool,        // the module is consolidating — back off instead of pushing
    suggestions: Vec<OverloadSuggestion>,
});

// One consolidation suggestion drawn from already-covered material (PRD v1.2 §6.6
// CR-6): a deck with cards due to drill, or a completed Unit to re-work. The user
// authors nothing — Train offers these.
dto!(ConsolidationItem {
    kind: String,             // "deck" | "unit"
    id: i64,                  // deck_id or unit_id
    title: String,            // deck name or unit name
    context: Option<String>,  // "N cards due" or "track · module"
    module_id: Option<i64>,   // the module a unit re-work logs against
});

// ---- Curriculum file → resource auto-linker (data wiring) -----------------

// One proposed link from a seeded resource to a document file on disk, with how
// it was matched and how strong the match is. Dry-run: the user approves before
// anything is written.
dto!(LinkProposal {
    resource_id: i64,
    resource_title: String,
    track_name: Option<String>,
    file_path: String,
    format: String, // epub | pdf | mobi | azw3 | djvu
    method: String, // isbn | title+author | title
    score: f64,
    already_linked: bool, // the resource already had a file_path
});

dto!(LinkScan {
    root: String,
    proposals: Vec<LinkProposal>,
    unmatched_resources: i64,
    files_scanned: i64,
    files_unused: i64,
});

// ---- Tagging (cross-cutting; PRD §5.1, §6.10) -----------------------------

dto!(Tag {
    id: i64,
    name: String,
    usage_count: i64, // how many entities carry it (0 if unused)
});

// ---- Incremental reading (PRD §6.5 [P3]) ----------------------------------

// One prioritized extract in the reading queue, with its source title. An
// extract is a `highlight` whose `priority` is set; the queue is highest-priority
// first. `card_id` is set once the extract has been turned into a cloze card.
dto!(ReadingExtract {
    id: i64,
    resource_id: i64,
    resource_title: String,
    quote: String,
    note: Option<String>,
    location: Option<String>,
    priority: i64,
    card_id: Option<i64>,
    processed: bool,
    created_at: String,
});

// A long text imported for incremental reading: a Resource plus its extract tally.
dto!(ReadingSource {
    resource_id: i64,
    title: String,
    author: Option<String>,
    has_text: bool,
    extracts_total: i64,
    extracts_pending: i64,
});

// ---- Memory palaces (PRD §5.1, §6.8 [P3]) ---------------------------------

// One stop on the route. `item` is what is placed there; once it has a backing
// card it reviews on the FSRS schedule. `card_state`/`due` mirror that card.
dto!(PalaceLocus {
    index: i64,
    locus: String,
    item: Option<String>,
    card_id: Option<i64>,
    card_state: Option<i64>,
    due: Option<String>,
});

dto!(MemoryPalace {
    id: i64,
    name: String,
    route: Option<String>,
    deck_id: Option<i64>,
    loci: Vec<PalaceLocus>,
    due_count: i64,   // placed-item cards currently due
    created_at: String,
});

// ---- Graph views (PRD §6.2 module DAG, §6.4 note network) -----------------

dto!(GraphNode {
    id: i64,
    label: String,
    group: String,  // track name (modules) or note_type (notes)
    layer: i64,     // topological depth for the module DAG; 0 for notes
    status: String, // module status / note type — drives colour
});

dto!(GraphEdge {
    from: i64,
    to: i64,
    kind: String, // "prereq" | "wikilink" | "entity"
});

dto!(Graph {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
});

// ---- Themed reviews → synthesis (PRD §6.5 [P3], §11(4)) -------------------

// Everything carrying a given tag, gathered for a synthesis workspace. The
// fragments seed a new permanent Note that closes the "knowledge compounds" loop.
dto!(ThemeFragment {
    entity_type: String, // note | highlight | card | resource
    entity_id: i64,
    title: String,
    body: String,
    source: Option<String>, // resource title for a highlight, etc.
});

dto!(ThemeWorkspace {
    tag: Tag,
    notes: Vec<ThemeFragment>,
    highlights: Vec<ThemeFragment>,
    cards: Vec<ThemeFragment>,
    resources: Vec<ThemeFragment>,
});
