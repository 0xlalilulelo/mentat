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
    sort_order: i64,
    created_at: String,
    updated_at: String,
});

// Composite views for the Curriculum/Map screen.
dto!(ModuleNode {
    module: Module,
    units: Vec<Unit>,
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

// A single card presented in a review session.
dto!(ReviewCard {
    id: i64,
    deck_id: i64,
    deck_name: String,
    card_type: String,
    front: Option<String>,
    back: Option<String>,
    cloze_text: Option<String>,
    state: i64,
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
});

dto!(SearchHit {
    entity_type: String, // note | resource | card
    entity_id: i64,
    title: String,
    snippet: String,
});
