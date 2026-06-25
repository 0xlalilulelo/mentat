-- =============================================================================
-- Mentat schema — v1
-- =============================================================================
-- The engine is generic: nothing here knows what "theology" or "statics" is.
-- The fifteen curriculum tracks are rows in `track`, not concepts in code.
-- Timestamps are ISO-8601 UTC strings. Booleans are 0/1 integers.
-- FSRS card state lives inline on `card`; the full history lives in `review_log`.
-- This script is idempotent (IF NOT EXISTS) and runs with foreign_keys briefly
-- disabled (see migrations.rs) so table-creation order is not load-bearing.
-- =============================================================================

-- Key/value settings, JSON-encoded values (retention target, new-card budget…).
CREATE TABLE IF NOT EXISTS setting (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

-- ---- Planning & structure -------------------------------------------------

CREATE TABLE IF NOT EXISTS track (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL,
  description TEXT,
  goal        TEXT,
  sort_order  INTEGER NOT NULL DEFAULT 0,
  archived    INTEGER NOT NULL DEFAULT 0,
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS resource (
  id             INTEGER PRIMARY KEY,
  title          TEXT NOT NULL,
  author         TEXT,
  edition        TEXT,
  translator     TEXT,
  isbn           TEXT,
  public_domain  INTEGER NOT NULL DEFAULT 0,
  acquire_status TEXT NOT NULL DEFAULT 'to-acquire', -- to-acquire|owned|reading|finished
  file_path      TEXT,
  track_id       INTEGER REFERENCES track(id) ON DELETE SET NULL,
  notes          TEXT,
  sort_order     INTEGER NOT NULL DEFAULT 0,
  created_at     TEXT NOT NULL,
  updated_at     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_resource_track ON resource(track_id);

CREATE TABLE IF NOT EXISTS module (
  id            INTEGER PRIMARY KEY,
  track_id      INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE,
  name          TEXT NOT NULL,
  outcome       TEXT,
  sort_order    INTEGER NOT NULL DEFAULT 0,
  mastery_level INTEGER NOT NULL DEFAULT 0,        -- Dreyfus tier 0..5
  status        TEXT NOT NULL DEFAULT 'planned',   -- planned|active|consolidating|done
  created_at    TEXT NOT NULL,
  updated_at    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_module_track ON module(track_id, sort_order);

-- Normalized prerequisites (resolved from module names at seed time).
CREATE TABLE IF NOT EXISTS module_prereq (
  module_id        INTEGER NOT NULL REFERENCES module(id) ON DELETE CASCADE,
  prereq_module_id INTEGER NOT NULL REFERENCES module(id) ON DELETE CASCADE,
  PRIMARY KEY (module_id, prereq_module_id)
);

CREATE TABLE IF NOT EXISTS unit (
  id          INTEGER PRIMARY KEY,
  module_id   INTEGER NOT NULL REFERENCES module(id) ON DELETE CASCADE,
  name        TEXT NOT NULL,
  resource_id INTEGER REFERENCES resource(id) ON DELETE SET NULL,
  sort_order  INTEGER NOT NULL DEFAULT 0,
  status      TEXT NOT NULL DEFAULT 'planned',    -- planned|active|consolidating|done
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_unit_module ON unit(module_id, sort_order);

CREATE TABLE IF NOT EXISTS phase (
  id         INTEGER PRIMARY KEY,
  name       TEXT NOT NULL,
  start_date TEXT,
  end_date   TEXT,
  sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS phase_module (
  phase_id  INTEGER NOT NULL REFERENCES phase(id) ON DELETE CASCADE,
  module_id INTEGER NOT NULL REFERENCES module(id) ON DELETE CASCADE,
  PRIMARY KEY (phase_id, module_id)
);

CREATE TABLE IF NOT EXISTS goal (
  id          INTEGER PRIMARY KEY,
  title       TEXT NOT NULL,
  detail      TEXT,
  track_id    INTEGER REFERENCES track(id) ON DELETE CASCADE,
  module_id   INTEGER REFERENCES module(id) ON DELETE CASCADE,
  target_date TEXT,
  achieved    INTEGER NOT NULL DEFAULT 0,
  created_at  TEXT NOT NULL
);

-- ---- Knowledge (notes + typed links) --------------------------------------

CREATE TABLE IF NOT EXISTS note (
  id         INTEGER PRIMARY KEY,
  title      TEXT,
  file_path  TEXT NOT NULL,                       -- relative to vault notes/
  note_type  TEXT NOT NULL DEFAULT 'permanent',   -- fleeting|literature|permanent|moc
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS link (
  id             INTEGER PRIMARY KEY,
  from_note_id   INTEGER NOT NULL REFERENCES note(id) ON DELETE CASCADE,
  to_entity_type TEXT NOT NULL,                   -- note|resource|module|unit|session|card
  to_entity_id   INTEGER NOT NULL,
  link_type      TEXT,
  created_at     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_link_from ON link(from_note_id);
CREATE INDEX IF NOT EXISTS idx_link_to ON link(to_entity_type, to_entity_id);

-- ---- Review (spaced repetition / FSRS) ------------------------------------

CREATE TABLE IF NOT EXISTS deck (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL,
  track_id    INTEGER REFERENCES track(id) ON DELETE SET NULL,
  module_id   INTEGER REFERENCES module(id) ON DELETE SET NULL,
  new_per_day INTEGER,                            -- per-deck sub-limit; NULL = share of global
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS card (
  id             INTEGER PRIMARY KEY,
  deck_id        INTEGER NOT NULL REFERENCES deck(id) ON DELETE CASCADE,
  card_type      TEXT NOT NULL DEFAULT 'basic',   -- basic|cloze
  front          TEXT,
  back           TEXT,
  cloze_text     TEXT,
  origin_type    TEXT,                            -- note|highlight|resource
  origin_id      INTEGER,
  -- FSRS state (mirrors rs_fsrs::Card)
  due            TEXT NOT NULL,
  stability      REAL NOT NULL DEFAULT 0,
  difficulty     REAL NOT NULL DEFAULT 0,
  elapsed_days   INTEGER NOT NULL DEFAULT 0,
  scheduled_days INTEGER NOT NULL DEFAULT 0,
  reps           INTEGER NOT NULL DEFAULT 0,
  lapses         INTEGER NOT NULL DEFAULT 0,
  state          INTEGER NOT NULL DEFAULT 0,      -- 0 new|1 learning|2 review|3 relearning
  last_review    TEXT,
  introduced_at  TEXT,                            -- first time it left 'new' (new-card budget)
  suspended      INTEGER NOT NULL DEFAULT 0,
  created_at     TEXT NOT NULL,
  updated_at     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_card_due ON card(due);
CREATE INDEX IF NOT EXISTS idx_card_deck ON card(deck_id);
CREATE INDEX IF NOT EXISTS idx_card_state ON card(state);

CREATE TABLE IF NOT EXISTS review_log (
  id             INTEGER PRIMARY KEY,
  card_id        INTEGER NOT NULL REFERENCES card(id) ON DELETE CASCADE,
  reviewed_at    TEXT NOT NULL,
  rating         INTEGER NOT NULL,                -- 1 Again|2 Hard|3 Good|4 Easy
  state          INTEGER NOT NULL,                -- card state BEFORE this review
  elapsed_days   INTEGER NOT NULL,
  scheduled_days INTEGER NOT NULL,
  duration_ms    INTEGER
);
CREATE INDEX IF NOT EXISTS idx_reviewlog_card ON review_log(card_id, reviewed_at);
CREATE INDEX IF NOT EXISTS idx_reviewlog_time ON review_log(reviewed_at);

CREATE TABLE IF NOT EXISTS memory_palace (
  id         INTEGER PRIMARY KEY,
  name       TEXT NOT NULL,
  route      TEXT,
  loci_json  TEXT,
  deck_id    INTEGER REFERENCES deck(id) ON DELETE SET NULL,
  created_at TEXT NOT NULL
);

-- ---- Library (reading + highlights) ---------------------------------------

CREATE TABLE IF NOT EXISTS highlight (
  id          INTEGER PRIMARY KEY,
  resource_id INTEGER NOT NULL REFERENCES resource(id) ON DELETE CASCADE,
  location    TEXT,
  quote       TEXT NOT NULL,
  note        TEXT,
  card_id     INTEGER REFERENCES card(id) ON DELETE SET NULL,
  processed   INTEGER NOT NULL DEFAULT 0,
  created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_highlight_resource ON highlight(resource_id);

-- ---- Logging (templated sessions + granular entries) ----------------------

CREATE TABLE IF NOT EXISTS session_template (
  id         INTEGER PRIMARY KEY,
  name       TEXT NOT NULL,
  track_id   INTEGER REFERENCES track(id) ON DELETE SET NULL,
  module_id  INTEGER REFERENCES module(id) ON DELETE SET NULL,
  domain     TEXT NOT NULL DEFAULT 'study',       -- physical|study|memory|reading|…
  plan_json  TEXT,                                -- planned steps/exercises & targets
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS session (
  id           INTEGER PRIMARY KEY,
  template_id  INTEGER REFERENCES session_template(id) ON DELETE SET NULL,
  module_id    INTEGER REFERENCES module(id) ON DELETE SET NULL,
  unit_id      INTEGER REFERENCES unit(id) ON DELETE SET NULL,
  date         TEXT NOT NULL,
  duration_min INTEGER,
  self_rating  INTEGER,                           -- 1..5
  note         TEXT,
  created_at   TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_session_date ON session(date);
CREATE INDEX IF NOT EXISTS idx_session_template ON session(template_id);

CREATE TABLE IF NOT EXISTS set_entry (
  id               INTEGER PRIMARY KEY,
  session_id       INTEGER NOT NULL REFERENCES session(id) ON DELETE CASCADE,
  exercise_or_step TEXT NOT NULL,
  metric_json      TEXT,                          -- {weight,reps,rpe} | {problems,pages,cards}
  sort_order       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_setentry_session ON set_entry(session_id);

-- ---- Cross-cutting (tags + attachments) -----------------------------------

CREATE TABLE IF NOT EXISTS tag (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
);

CREATE TABLE IF NOT EXISTS entity_tag (
  tag_id      INTEGER NOT NULL REFERENCES tag(id) ON DELETE CASCADE,
  entity_type TEXT NOT NULL,
  entity_id   INTEGER NOT NULL,
  PRIMARY KEY (tag_id, entity_type, entity_id)
);
CREATE INDEX IF NOT EXISTS idx_entitytag_entity ON entity_tag(entity_type, entity_id);

CREATE TABLE IF NOT EXISTS attachment (
  id          INTEGER PRIMARY KEY,
  entity_type TEXT NOT NULL,
  entity_id   INTEGER NOT NULL,
  file_path   TEXT NOT NULL,
  kind        TEXT,
  created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_attachment_entity ON attachment(entity_type, entity_id);
