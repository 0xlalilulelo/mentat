import { describe, expect, it } from "vitest";
import type { ModuleNode, Subunit, Track, TrackTree, UnitNode } from "../api/types";
import {
  bookAction,
  currentUnit,
  filterTracks,
  moduleProgress,
  plural,
  splitTitle,
  startPrompt,
  initialTrack,
  selectionForFilter,
  summarizeTrack,
  trackCounts,
  unitProgress,
} from "./curriculumView";

let nextId = 1;

function sub(status: string, name = "Ch"): Subunit {
  const id = nextId++;
  return { id, unitId: 0, name: `${name} ${id}`, sortOrder: id, kind: null, status, doneAt: null };
}

function unit(name: string, status: string, subs: Subunit[] = [], resourceId: number | null = 7): UnitNode {
  const id = nextId++;
  return {
    unit: { id, moduleId: 0, name, resourceId, sortOrder: id, status, createdAt: "", updatedAt: "" },
    subunits: subs,
  };
}

function mod(name: string, status: string, units: UnitNode[]): ModuleNode {
  const id = nextId++;
  return {
    module: {
      id,
      trackId: 0,
      name,
      outcome: null,
      sortOrder: id,
      masteryLevel: 0,
      status,
      progressionJson: null,
      createdAt: "",
      updatedAt: "",
    },
    units,
    prereqIds: [],
  };
}

function tree(name: string, modules: ModuleNode[], archived = false): TrackTree {
  const track: Track = {
    id: nextId++,
    name,
    description: null,
    goal: null,
    sortOrder: 0,
    archived,
    pacing: "completion",
    cadence: null,
    createdAt: "",
    updatedAt: "",
  };
  return { track, modules };
}

describe("splitTitle", () => {
  it("splits the seed's 'Author — Title' form", () => {
    expect(splitTitle("Adler & Van Doren — How to Read a Book")).toEqual({
      title: "How to Read a Book",
      author: "Adler & Van Doren",
    });
  });

  it("keeps later dashes inside the title", () => {
    expect(splitTitle("Mounce — Basics — Grammar")).toEqual({
      title: "Basics — Grammar",
      author: "Mounce",
    });
  });

  it("returns the whole name when there is no author part", () => {
    expect(splitTitle("A scholarly study Bible (NRSV)")).toEqual({
      title: "A scholarly study Bible (NRSV)",
      author: null,
    });
    expect(splitTitle(" — Odd")).toEqual({ title: "— Odd", author: null });
  });
});

describe("plural", () => {
  it("picks the singular for exactly one", () => {
    expect(plural(1, "module")).toBe("1 module");
    expect(plural(0, "module")).toBe("0 modules");
    expect(plural(6, "module")).toBe("6 modules");
    expect(plural(2, "entry", "entries")).toBe("2 entries");
  });
});

describe("unitProgress", () => {
  it("counts chapters for a book that has them", () => {
    const u = unit("A — B", "active", [sub("done"), sub("planned"), sub("planned"), sub("planned")]);
    expect(unitProgress(u)).toEqual({ done: 1, total: 4, percent: 25, hasChapters: true });
  });

  it("is all or nothing for a whole-work book", () => {
    expect(unitProgress(unit("A — B", "done"))).toEqual({
      done: 1,
      total: 1,
      percent: 100,
      hasChapters: false,
    });
    expect(unitProgress(unit("A — B", "active")).percent).toBe(0);
  });
});

describe("moduleProgress", () => {
  it("counts finished books and averages partial ones into the bar", () => {
    const m = mod("M", "active", [
      unit("A — One", "done"),
      unit("A — Two", "active", [sub("done"), sub("planned")]),
    ]);
    expect(moduleProgress(m)).toEqual({ done: 1, total: 2, percent: 75 });
  });

  it("is zero for a module with no books", () => {
    expect(moduleProgress(mod("M", "planned", []))).toEqual({ done: 0, total: 0, percent: 0 });
  });
});

describe("currentUnit", () => {
  it("is the first unfinished book", () => {
    const second = unit("A — Two", "planned");
    const m = mod("M", "active", [unit("A — One", "done"), second, unit("A — Three", "planned")]);
    expect(currentUnit(m)).toBe(second);
  });

  it("is null when every book is done", () => {
    expect(currentUnit(mod("M", "done", [unit("A — One", "done")]))).toBeNull();
  });
});

describe("summarizeTrack", () => {
  it("marks a track with an active module as active and names the next chapter", () => {
    const next = sub("planned", "Learning Greek");
    const t = tree("Languages", [
      mod("Koine", "active", [unit("Mounce — Grammar", "active", [sub("done"), next])]),
      mod("Latin", "planned", [unit("Wheelock — Latin", "planned")]),
    ]);
    const s = summarizeTrack(t);
    expect(s.state).toBe("active");
    expect(s.booksDone).toBe(0);
    expect(s.booksTotal).toBe(2);
    expect(s.percent).toBe(25);
    expect(s.next).toBe(`Next: Grammar, ${next.name}`);
  });

  it("says Start when nothing in the track has been touched", () => {
    const t = tree("Method", [mod("M", "active", [unit("Adler — How to Read a Book", "planned")])]);
    expect(summarizeTrack(t).next).toBe("Start: How to Read a Book");
  });

  it("treats a consolidating module as active", () => {
    const t = tree("T", [mod("M", "consolidating", [unit("A — B", "done")])]);
    expect(summarizeTrack(t).state).toBe("active");
  });

  it("is queued with no active module, finished when all are done, archived when archived", () => {
    expect(summarizeTrack(tree("Q", [mod("M", "planned", [unit("A — B", "planned")])])).state).toBe(
      "queued",
    );
    const done = summarizeTrack(tree("D", [mod("M", "done", [unit("A — B", "done")])]));
    expect(done.state).toBe("done");
    expect(done.next).toBe("Finished");
    const arch = summarizeTrack(tree("A", [mod("M", "active", [unit("A — B", "planned")])], true));
    expect(arch.state).toBe("archived");
    expect(arch.next).toBe("Hidden from Today");
  });

  it("is queued, not finished, when it has no modules", () => {
    expect(summarizeTrack(tree("Empty", [])).state).toBe("queued");
  });
});

describe("filterTracks and trackCounts", () => {
  const summaries = [
    summarizeTrack(tree("Active", [mod("M", "active", [unit("A — B", "planned")])])),
    summarizeTrack(tree("Queued", [mod("M", "planned", [unit("A — B", "planned")])])),
    summarizeTrack(tree("Done", [mod("M", "done", [unit("A — B", "done")])])),
    summarizeTrack(tree("Gone", [mod("M", "active", [unit("A — B", "planned")])], true)),
  ];

  it("shows active tracks, everything not archived, or only archived", () => {
    expect(filterTracks(summaries, "active").map((s) => s.name)).toEqual(["Active"]);
    expect(filterTracks(summaries, "all").map((s) => s.name)).toEqual(["Active", "Queued", "Done"]);
    expect(filterTracks(summaries, "archived").map((s) => s.name)).toEqual(["Gone"]);
  });

  it("counts each filter", () => {
    expect(trackCounts(summaries)).toEqual({ active: 1, all: 3, archived: 1 });
  });
});

describe("startPrompt", () => {
  it("names the first book of an active module nobody has started", () => {
    const first = unit("Adler & Van Doren — How to Read a Book", "planned");
    const m = mod("M", "active", [first, unit("Bauer — The Well-Educated Mind", "planned")]);
    expect(startPrompt(m)).toEqual({ unit: first, title: "How to Read a Book" });
  });

  it("is absent once anything is under way, or when the module is not active", () => {
    expect(startPrompt(mod("M", "active", [unit("A — B", "active")]))).toBeNull();
    expect(
      startPrompt(mod("M", "active", [unit("A — B", "planned", [sub("done"), sub("planned")])])),
    ).toBeNull();
    expect(startPrompt(mod("M", "planned", [unit("A — B", "planned")]))).toBeNull();
    expect(startPrompt(mod("M", "active", []))).toBeNull();
  });
});

describe("bookAction", () => {
  it("offers Read then Continue on the current book of an active module", () => {
    const fresh = unit("A — B", "planned", [sub("planned")]);
    expect(bookAction(mod("M", "active", [fresh]), fresh)).toBe("Read");
    const begun = unit("A — B", "active", [sub("done"), sub("planned")]);
    expect(bookAction(mod("M", "active", [begun]), begun)).toBe("Continue");
  });

  it("offers nothing on other books, finished books, practice steps or idle modules", () => {
    const first = unit("A — One", "planned");
    const later = unit("A — Two", "planned");
    const m = mod("M", "active", [first, later]);
    expect(bookAction(m, later)).toBeNull();
    const done = unit("A — Done", "done");
    expect(bookAction(mod("M", "active", [done]), done)).toBeNull();
    const practice = unit("Daily drill", "planned", [], null);
    expect(bookAction(mod("M", "active", [practice]), practice)).toBeNull();
    const idle = unit("A — B", "planned");
    expect(bookAction(mod("M", "planned", [idle]), idle)).toBeNull();
  });
});

describe("initialTrack", () => {
  const active = summarizeTrack(tree("A", [mod("M", "active", [unit("X — One", "planned")])]));
  const queued = summarizeTrack(tree("Q", [mod("M", "planned", [unit("X — One", "planned")])]));
  const archived = summarizeTrack(tree("Z", [mod("M", "planned", [])], true));

  it("prefers the first active track", () => {
    expect(initialTrack([archived, queued, active])).toBe(active);
  });

  it("falls back to a track that is not archived before an archived one", () => {
    expect(initialTrack([archived, queued])).toBe(queued);
    expect(initialTrack([archived])).toBe(archived);
    expect(initialTrack([])).toBeNull();
  });
});

describe("selectionForFilter", () => {
  const active = summarizeTrack(tree("A", [mod("M", "active", [unit("X — One", "planned")])]));
  const archived = summarizeTrack(tree("Z", [mod("M", "planned", [])], true));
  const all = [active, archived].map((s, i) => ({ ...s, id: i + 1 }));

  it("keeps the selection while the filter still lists it", () => {
    expect(selectionForFilter(all, "all", 1)).toBe(1);
  });

  it("moves to the first listed track when the selection is filtered out", () => {
    expect(selectionForFilter(all, "archived", 1)).toBe(2);
    expect(selectionForFilter(all, "active", 2)).toBe(1);
  });

  it("keeps the selection when the filter lists nothing", () => {
    expect(selectionForFilter([all[0]], "archived", 1)).toBe(1);
  });
});

describe("queued track wording", () => {
  it("skips books left unfinished in a module already marked done", () => {
    const t = tree("Q", [
      mod("Old", "done", [unit("X — Skipped", "planned")]),
      mod("New", "planned", [unit("Y — Upcoming", "planned")]),
    ]);
    expect(summarizeTrack(t).next).toBe("Queued: Upcoming");
  });
});
