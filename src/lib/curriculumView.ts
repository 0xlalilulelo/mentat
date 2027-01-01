import type { ModuleNode, TrackTree, UnitNode } from "../api/types";

// Pure view logic for the Curriculum screen: progress, the track overview, and
// which prompt or action a module and its books show.

export type TrackState = "active" | "queued" | "done" | "archived";
export type TrackFilter = "active" | "all" | "archived";

export interface TitleParts {
  title: string;
  author: string | null;
}

export interface Progress {
  done: number;
  total: number;
  percent: number;
}

export interface UnitProgress extends Progress {
  hasChapters: boolean;
}

export interface TrackSummary {
  id: number;
  name: string;
  state: TrackState;
  booksDone: number;
  booksTotal: number;
  percent: number;
  next: string;
}

const AUTHOR_SEPARATOR = " — ";

/** The seed names a unit "Author — Title"; anything else is all title. */
export function splitTitle(name: string): TitleParts {
  const at = name.indexOf(AUTHOR_SEPARATOR);
  const author = at > 0 ? name.slice(0, at).trim() : "";
  if (!author) return { title: name.trim(), author: null };
  return { title: name.slice(at + AUTHOR_SEPARATOR.length).trim(), author };
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

function percentOf(done: number, total: number): number {
  return total > 0 ? Math.round((done / total) * 100) : 0;
}

/** Chapters ticked, or all-or-nothing for a book with no chapter list. */
export function unitProgress(node: UnitNode): UnitProgress {
  if (node.subunits.length === 0) {
    const done = node.unit.status === "done" ? 1 : 0;
    return { done, total: 1, percent: done * 100, hasChapters: false };
  }
  const done = node.subunits.filter((s) => s.status === "done").length;
  const total = node.subunits.length;
  return { done, total, percent: percentOf(done, total), hasChapters: true };
}

function isUnitDone(node: UnitNode): boolean {
  return node.unit.status === "done";
}

function isUnitStarted(node: UnitNode): boolean {
  return node.unit.status !== "planned" || node.subunits.some((s) => s.status === "done");
}

/** Books finished, with half-read books counted into the bar's percentage. */
export function moduleProgress(node: ModuleNode): Progress {
  const total = node.units.length;
  if (total === 0) return { done: 0, total: 0, percent: 0 };
  const done = node.units.filter(isUnitDone).length;
  const share = node.units.reduce(
    (sum, u) => sum + (isUnitDone(u) ? 100 : unitProgress(u).percent),
    0,
  );
  return { done, total, percent: Math.round(share / total) };
}

/** The first unfinished book: the one a module is waiting on. */
export function currentUnit(node: ModuleNode): UnitNode | null {
  return node.units.find((u) => !isUnitDone(u)) ?? null;
}

function isModuleLive(node: ModuleNode): boolean {
  return node.module.status === "active" || node.module.status === "consolidating";
}

function trackState(tree: TrackTree): TrackState {
  if (tree.track.archived) return "archived";
  if (tree.modules.some(isModuleLive)) return "active";
  const allDone = tree.modules.length > 0 && tree.modules.every((m) => m.module.status === "done");
  return allDone ? "done" : "queued";
}

function nextLine(tree: TrackTree, state: TrackState): string {
  if (state === "done") return "Finished";
  if (state === "archived") return "Hidden from Today";
  const pool =
    state === "active"
      ? tree.modules.filter(isModuleLive)
      : tree.modules.filter((m) => m.module.status !== "done");
  const unit = pool.map(currentUnit).find((u) => u !== null) ?? null;
  if (!unit) return state === "active" ? "Consolidating: keep its cards in review" : "Queued";
  const { title } = splitTitle(unit.unit.name);
  const started = tree.modules.some((m) => m.units.some(isUnitStarted));
  if (!started) return state === "active" ? `Start: ${title}` : `Queued: ${title}`;
  const chapter = unit.subunits.find((s) => s.status !== "done");
  return chapter ? `Next: ${title}, ${chapter.name}` : `Next: ${title}`;
}

export function summarizeTrack(tree: TrackTree): TrackSummary {
  const state = trackState(tree);
  const units = tree.modules.flatMap((m) => m.units);
  const booksDone = units.filter(isUnitDone).length;
  const share = units.reduce((sum, u) => sum + (isUnitDone(u) ? 100 : unitProgress(u).percent), 0);
  return {
    id: tree.track.id,
    name: tree.track.name,
    state,
    booksDone,
    booksTotal: units.length,
    percent: units.length > 0 ? Math.round(share / units.length) : 0,
    next: nextLine(tree, state),
  };
}

export function filterTracks(summaries: TrackSummary[], filter: TrackFilter): TrackSummary[] {
  if (filter === "archived") return summaries.filter((s) => s.state === "archived");
  if (filter === "active") return summaries.filter((s) => s.state === "active");
  return summaries.filter((s) => s.state !== "archived");
}

export function trackCounts(summaries: TrackSummary[]): Record<TrackFilter, number> {
  return {
    active: filterTracks(summaries, "active").length,
    all: filterTracks(summaries, "all").length,
    archived: filterTracks(summaries, "archived").length,
  };
}

/** The track the screen opens on: an active one, else any that is not archived. */
export function initialTrack(summaries: TrackSummary[]): TrackSummary | null {
  return (
    summaries.find((s) => s.state === "active") ??
    summaries.find((s) => s.state !== "archived") ??
    summaries[0] ??
    null
  );
}

/** Keep the selection if the filter still lists it; otherwise move to the first
 *  track it does list, so the detail below always matches the list above. */
export function selectionForFilter(
  summaries: TrackSummary[],
  filter: TrackFilter,
  selected: number | null,
): number | null {
  const listed = filterTracks(summaries, filter);
  if (listed.length === 0 || listed.some((s) => s.id === selected)) return selected;
  return listed[0].id;
}

/** The "start here" prompt: an active module where nothing has been begun. */
export function startPrompt(node: ModuleNode): { unit: UnitNode; title: string } | null {
  if (node.module.status !== "active" || node.units.length === 0) return null;
  if (node.units.some(isUnitStarted)) return null;
  const unit = node.units[0];
  return { unit, title: splitTitle(unit.unit.name).title };
}

/** The one action a book row shows: only the current book of a live module. */
export function bookAction(node: ModuleNode, unit: UnitNode): "Read" | "Continue" | null {
  if (!isModuleLive(node) || unit.unit.resourceId === null) return null;
  if (currentUnit(node) !== unit) return null;
  return isUnitStarted(unit) ? "Continue" : "Read";
}
