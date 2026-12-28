import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "../api";
import type {
  BundledPack,
  CurriculumStats,
  CycleBrief,
  CycleDetails,
  CycleTarget,
  // (CycleDeleteReport flows through api.deleteCycle's return type)
  Deck,
  DurabilityStatus,
  LeechCard,
  LinkScan,
  ModuleBrief,
  PackImportReport,
  RestoreTestResult,
  Settings as SettingsT,
  SnapshotInfo,
  VaultInfo,
} from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { applyChoice, onThemeChange, storedChoice, type ThemeChoice } from "../lib/theme";
import { useToast } from "../components/toast";
import { Btn, Empty, ErrorBanner, Field, Panel, Pill, Spinner, Stat } from "../components/ui";
import { confirmAction } from "../lib/confirm";
import { About } from "./About";

function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

// Theme choice (Brand Language §03): dark obsidian is the default; "system"
// follows the OS preference live (theme.ts subscribes to the media query).
function Appearance() {
  const [choice, setChoice] = useState<ThemeChoice>(() => storedChoice());

  // The title-bar toggle changes the stored choice too — mirror it here.
  useEffect(() => onThemeChange(() => setChoice(storedChoice())), []);

  const select = (next: ThemeChoice) => {
    setChoice(next);
    applyChoice(next);
  };

  const OPTIONS: { id: ThemeChoice; label: string; hint: string }[] = [
    { id: "dark", label: "Dark", hint: "obsidian & gold — the default" },
    { id: "light", label: "Light", hint: "paper & ink" },
    { id: "system", label: "System", hint: "follow the OS" },
  ];

  return (
    <Panel title="Appearance">
      <div className="row">
        {OPTIONS.map((o) => (
          <Btn
            key={o.id}
            variant={choice === o.id ? "primary" : "ghost"}
            title={o.hint}
            aria-pressed={choice === o.id}
            onClick={() => select(o.id)}
          >
            {o.label}
          </Btn>
        ))}
      </div>
    </Panel>
  );
}

export default function Settings() {
  const toast = useToast();
  const settings = useAsync<SettingsT>(() => api.getSettings(), []);
  const vault = useAsync<VaultInfo>(() => api.vaultInfo(), []);
  const stats = useAsync<CurriculumStats>(() => api.curriculumStats(), []);
  const backups = useAsync<SnapshotInfo[]>(() => api.listBackups(), []);

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Settings &amp; Data</h1>
          <div className="subtitle">Durability is a first-class feature here.</div>
        </div>
      </div>

      <Appearance />

      {stats.data && (
        <Panel
          title="Curriculum loaded as data"
          action={
            <Btn
              variant="ghost"
              onClick={async () => {
                // Additive backfill (v1.5 CR-8): pull chapter sub-units that a
                // newer bundled seed defines for units this vault already has.
                try {
                  const r = await api.syncSubunitsFromSeed();
                  toast(
                    r.inserted > 0
                      ? `Added ${r.inserted} sub-unit(s) across ${r.unitsMatched} unit(s)`
                      : "Sub-units already up to date",
                  );
                  void stats.reload();
                } catch (e) {
                  toast(getErrorMessage(e), true);
                }
              }}
            >
              Sync sub-units
            </Btn>
          }
        >
          <div className="grid grid-4">
            <Stat accent value={stats.data.tracks} label="Tracks" />
            <Stat value={stats.data.modules} label="Modules" />
            <Stat value={stats.data.units} label="Units" />
            <Stat value={stats.data.resources} label="Resources" />
          </div>
          <div className="grid grid-4" style={{ marginTop: 14 }}>
            <Stat value={stats.data.phases} label="Phases" />
            <Stat value={stats.data.decks} label="Decks" />
            <Stat value={stats.data.cards} label="Cards" />
            <div />
          </div>
        </Panel>
      )}

      {settings.loading && <Spinner />}
      {settings.error && <ErrorBanner message={settings.error} onRetry={settings.reload} />}
      {settings.data && (
        <Scheduling current={settings.data} onSaved={() => void settings.reload()} />
      )}

      <Decks />

      <Leeches />

      <CardPacks onImported={() => void stats.reload()} />

      <TagMapping />

      <TrainingCycles onImported={() => void stats.reload()} />

      <Panel
        title="Backups (3-2-1 · grandfather-father-son)"
        action={
          <div className="row">
            <Btn
              variant="ghost"
              onClick={async () => {
                try {
                  const path = await api.exportNow();
                  toast(`Exported to ${path}`);
                } catch (e) {
                  toast(getErrorMessage(e), true);
                }
              }}
            >
              Export
            </Btn>
            <Btn
              variant="primary"
              onClick={async () => {
                try {
                  const r = await api.backupNow();
                  toast(`Backed up (${r.created.length} snapshot${r.created.length === 1 ? "" : "s"})`);
                  void backups.reload();
                } catch (e) {
                  toast(getErrorMessage(e), true);
                }
              }}
            >
              Back up now
            </Btn>
          </div>
        }
      >
        {vault.data && (
          <div className="muted mono" style={{ fontSize: 12, marginBottom: 12 }}>
            {vault.data.path}
          </div>
        )}
        {backups.loading && <Spinner />}
        {backups.data && backups.data.length === 0 && (
          <Empty>No snapshots yet. A snapshot is taken on app close, or back up now.</Empty>
        )}
        {backups.data && backups.data.length > 0 && (
          <div className="list">
            {backups.data.map((s) => (
              <div key={s.path} className="list-item" style={{ cursor: "default" }}>
                <Pill tone={s.tier === "monthly" ? "accent" : undefined}>{s.tier}</Pill>
                <div className="grow">
                  <div className="title">{s.createdAt.replace("T", " ").replace("Z", " UTC")}</div>
                  <div className="sub">{fmtBytes(s.sizeBytes)}</div>
                </div>
                <Btn
                  variant="danger"
                  onClick={async () => {
                    if (!(await confirmAction("Restore this snapshot? A safety backup is taken first."))) return;
                    try {
                      const st = await api.restoreBackup(s.path);
                      toast(`Restored — ${st.tracks} tracks, ${st.cards} cards`);
                      void stats.reload();
                      void backups.reload();
                    } catch (e) {
                      toast(getErrorMessage(e), true);
                    }
                  }}
                >
                  Restore
                </Btn>
              </div>
            ))}
          </div>
        )}
      </Panel>

      <Durability />

      <LibraryLinker onApplied={() => void stats.reload()} />

      {stats.data && stats.data.tracks === 0 && (
        <Panel title="Seed the curriculum">
          <p className="dim" style={{ marginTop: 0 }}>
            This vault is empty. Import a curriculum JSON (authored in YAML) to populate it.
          </p>
          <Btn
            variant="primary"
            onClick={async () => {
              try {
                const picked = await open({
                  multiple: false,
                  filters: [{ name: "JSON", extensions: ["json"] }],
                });
                if (typeof picked === "string") {
                  const st = await api.importSeedFromPath(picked);
                  toast(`Imported ${st.tracks} tracks, ${st.units} units`);
                  void stats.reload();
                }
              } catch (e) {
                toast(getErrorMessage(e), true);
              }
            }}
          >
            Choose JSON…
          </Btn>
        </Panel>
      )}

      <About />
    </>
  );
}

// Card packs (Impl. Update v1.5, CR-5): bulk vocabulary/paradigm decks.
// Import is additive and idempotent — re-importing upserts by key and never
// touches FSRS scheduling state, so it is safe on a live vault.
function CardPacks({ onImported }: { onImported: () => void }) {
  const toast = useToast();
  const packs = useAsync<BundledPack[]>(() => api.listBundledPacks(), []);
  const [busy, setBusy] = useState<string | null>(null);

  const report = (r: PackImportReport) => {
    toast(
      `${r.deckName}: ${r.inserted} new, ${r.updated} updated, ${r.unchanged} unchanged`,
    );
    onImported();
  };

  const importBundled = async (pack: string) => {
    setBusy(pack);
    try {
      report(await api.importBundledPack(pack));
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(null);
    }
  };

  const importFromFile = async () => {
    try {
      const picked = await open({
        multiple: false,
        filters: [{ name: "Card pack JSON", extensions: ["json"] }],
      });
      if (typeof picked === "string") {
        setBusy(picked);
        report(await api.importCardPackFromPath(picked));
      }
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(null);
    }
  };

  return (
    <Panel
      title="Card packs"
      action={
        <Btn variant="ghost" onClick={importFromFile}>
          Import from file…
        </Btn>
      }
    >
      <p className="dim" style={{ marginTop: 0 }}>
        Bulk decks (vocabulary, paradigms) as data. Re-importing updates card
        text without touching review scheduling.
      </p>
      {packs.loading && <Spinner />}
      {packs.error && <ErrorBanner message={packs.error} onRetry={packs.reload} />}
      {packs.data && packs.data.length === 0 && (
        <Empty>No bundled packs in this build. Import one from a file.</Empty>
      )}
      {packs.data && packs.data.length > 0 && (
        <div className="list">
          {packs.data.map((p) => (
            <div key={p.pack} className="list-item" style={{ cursor: "default" }}>
              <div className="grow">
                <div className="title">{p.deckName}</div>
                <div className="sub">
                  {p.pack} · {p.cards.toLocaleString()} cards
                </div>
              </div>
              <Btn
                variant="primary"
                disabled={busy !== null}
                onClick={() => void importBundled(p.pack)}
              >
                {busy === p.pack ? "Importing…" : "Import"}
              </Btn>
            </div>
          ))}
        </div>
      )}
    </Panel>
  );
}

// The most recent Monday (local), as YYYY-MM-DD — the default Week-1 anchor.
function lastMonday(): string {
  const d = new Date();
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(
    d.getDate(),
  ).padStart(2, "0")}`;
}

// Training cycles (Impl. Update v1.6, CR-6): periodized programs uploaded as
// Excel workbooks. The Week-1 Monday date anchors any actuals already filled
// into the sheet (they become real Train history); the cycle then resumes at
// its first unlogged session.
// The date field is only read at import time; remember the last value so
// revisiting Settings doesn't silently reset it to "last Monday".
const WEEK1_KEY = "mentat.cycleWeek1Monday";

function TrainingCycles({ onImported }: { onImported: () => void }) {
  const toast = useToast();
  const cycles = useAsync<CycleBrief[]>(() => api.listCycles(), []);
  const targets = useAsync<CycleTarget[]>(() => api.cycleTargetTracks(), []);
  const [startDate, setStartDateState] = useState<string>(
    () => localStorage.getItem(WEEK1_KEY) ?? lastMonday(),
  );
  const setStartDate = (v: string) => {
    setStartDateState(v);
    localStorage.setItem(WEEK1_KEY, v);
  };
  const [trackId, setTrackId] = useState<number | "">("");
  const [busy, setBusy] = useState(false);
  // Details accordion (CR-9): one cycle expanded at a time, loaded on demand.
  const [openId, setOpenId] = useState<number | null>(null);
  const [details, setDetails] = useState<CycleDetails | null>(null);

  const toggleDetails = async (id: number) => {
    if (openId === id) {
      setOpenId(null);
      setDetails(null);
      return;
    }
    try {
      setDetails(await api.cycleDetails(id));
      setOpenId(id);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const importXlsx = async () => {
    const target = trackId !== "" ? trackId : (targets.data?.[0]?.trackId ?? null);
    if (target == null) {
      toast("No scheduled track to import a cycle into", true);
      return;
    }
    if (!/^\d{4}-\d{2}-\d{2}$/.test(startDate)) {
      toast("Week-1 Monday must be YYYY-MM-DD", true);
      return;
    }
    try {
      const picked = await open({
        multiple: false,
        filters: [{ name: "Excel workbook", extensions: ["xlsx"] }],
      });
      if (typeof picked !== "string") return;
      setBusy(true);
      const r = await api.importCycleXlsx(picked, target, startDate);
      toast(
        `${r.name}: ${r.slots} sessions` +
          (r.sessionsImported > 0 ? ` · ${r.sessionsImported} imported as history` : "") +
          (r.resumeLabel ? ` · next: ${r.resumeLabel}` : " · complete"),
      );
      void cycles.reload();
      onImported();
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel
      title="Training cycles"
      action={
        <Btn variant="primary" onClick={() => void importXlsx()} disabled={busy}>
          {busy ? "Importing…" : "Import cycle (.xlsx)…"}
        </Btn>
      }
    >
      <p className="dim" style={{ marginTop: 0 }}>
        A cycle workbook becomes a module on its track; Today prescribes its
        sessions in order. Actuals already in the sheet import as history.
      </p>
      <div className="row" style={{ gap: 14, marginBottom: 12, alignItems: "flex-end" }}>
        <Field label="Week-1 Monday" hint="anchors dates for actuals already in the sheet">
          <input
            type="date"
            value={startDate}
            onChange={(e) => setStartDate(e.target.value)}
          />
        </Field>
        {(targets.data?.length ?? 0) > 1 && (
          <Field label="Track">
            <select
              value={trackId}
              onChange={(e) => setTrackId(e.target.value === "" ? "" : Number(e.target.value))}
            >
              {(targets.data ?? []).map((t) => (
                <option key={t.trackId} value={t.trackId}>
                  {t.trackName}
                </option>
              ))}
            </select>
          </Field>
        )}
      </div>
      {cycles.loading && <Spinner />}
      {cycles.error && <ErrorBanner message={cycles.error} onRetry={cycles.reload} />}
      {cycles.data && cycles.data.length === 0 && (
        <Empty>No cycles yet. Import a cycle workbook to put one on the path.</Empty>
      )}
      {cycles.data && cycles.data.length > 0 && (
        <div className="list">
          {cycles.data.map((c) => {
            const pct =
              c.totalSlots > 0 ? Math.round((c.loggedSlots / c.totalSlots) * 100) : 0;
            const complete = c.totalSlots > 0 && c.loggedSlots === c.totalSlots;
            return (
              <div key={c.id}>
              <div className="list-item" style={{ cursor: "default" }}>
                <Pill tone={complete ? "done" : "accent"}>
                  {complete ? "complete" : `${pct}%`}
                </Pill>
                <div className="grow">
                  <div className="title">{c.name}</div>
                  <div className="sub">
                    {c.trackName} · {c.weeks} wk · {c.loggedSlots}/{c.totalSlots} sessions
                    {c.startDate ? ` · started ${c.startDate}` : ""}
                  </div>
                </div>
                <Btn variant="ghost" onClick={() => void toggleDetails(c.id)}>
                  {openId === c.id ? "Hide" : "Details"}
                </Btn>
                <Btn
                  variant="ghost"
                  onClick={async () => {
                    // CR-10: the per-exercise e1RM report that seeds the next
                    // cycle's training maxes.
                    try {
                      const path = await api.exportCycleResults(c.id);
                      toast(`Results exported to ${path}`);
                    } catch (e) {
                      toast(getErrorMessage(e), true);
                    }
                  }}
                >
                  Export results
                </Btn>
                <Btn
                  variant="danger"
                  onClick={async () => {
                    if (
                      !(await confirmAction(
                        `Delete "${c.name}"? Its spreadsheet-imported history is removed; ` +
                          "sessions you logged in the app are kept. Use this to redo a " +
                          "bad import (e.g. a wrong Week-1 Monday), then import again.",
                      ))
                    )
                      return;
                    try {
                      const r = await api.deleteCycle(c.id);
                      toast(
                        `${r.name} deleted — ${r.deletedSessions} imported session(s) removed` +
                          (r.keptSessions > 0 ? `, ${r.keptSessions} app-logged kept` : ""),
                      );
                      if (openId === c.id) {
                        setOpenId(null);
                        setDetails(null);
                      }
                      void cycles.reload();
                      onImported();
                    } catch (e) {
                      toast(getErrorMessage(e), true);
                    }
                  }}
                >
                  Delete
                </Btn>
              </div>
              {openId === c.id && details && (
                <div style={{ padding: "10px 14px 16px" }}>
                  <div className="row" style={{ gap: 6, flexWrap: "wrap", marginBottom: 10 }}>
                    {details.weeks.map((w) => (
                      <Pill
                        key={w.week}
                        tone={
                          w.logged === w.total
                            ? "done"
                            : w.logged > 0
                              ? "accent"
                              : undefined
                        }
                      >
                        Wk {w.week} · {w.logged}/{w.total}
                      </Pill>
                    ))}
                  </div>
                  {details.notes && (
                    <pre
                      className="mono dim"
                      style={{
                        whiteSpace: "pre-wrap",
                        fontSize: 12,
                        lineHeight: 1.5,
                        maxHeight: 320,
                        overflowY: "auto",
                        margin: 0,
                      }}
                    >
                      {details.notes}
                    </pre>
                  )}
                </div>
              )}
              </div>
            );
          })}
        </div>
      )}
    </Panel>
  );
}

function Durability() {
  const toast = useToast();
  const status = useAsync<DurabilityStatus>(() => api.durabilityStatus(), []);
  const [busy, setBusy] = useState(false);
  const [lastTest, setLastTest] = useState<RestoreTestResult | null>(null);

  const testRestore = async () => {
    setBusy(true);
    try {
      const r = await api.restoreTest();
      setLastTest(r);
      toast(
        r.integrityOk
          ? `Restore verified · ${r.tracks} tracks, ${r.cards} cards`
          : "Restore test FAILED its integrity check",
        !r.integrityOk,
      );
      void status.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  const markOffsite = async () => {
    try {
      await api.recordOffsiteCopy();
      toast("Off-site copy date recorded");
      void status.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const ago = (days: number | null, at: string | null) =>
    at == null ? "never" : days === 0 ? "today" : `${days}d ago`;

  const s = status.data;
  return (
    <Panel title="Durability — tested restore & 3-2-1">
      <p className="dim" style={{ marginTop: 0 }}>
        A backup you can&apos;t restore isn&apos;t a backup. Test the restore path on a schedule, and
        keep three copies on two media with one off-site (3-2-1).
      </p>
      {status.loading && <Spinner />}
      {s && (
        <>
          <div className="grid grid-2" style={{ gap: 12 }}>
            <div className={`durability-card ${s.restoreTestDue ? "due" : ""}`}>
              <div className="muted" style={{ fontSize: 12 }}>LAST RESTORE TEST</div>
              <div style={{ fontSize: 18, fontWeight: 600 }}>
                {ago(s.daysSinceRestoreTest, s.lastRestoreTestAt)}
              </div>
              {s.restoreTestDue && (
                <div className="due-flag">due — verify a snapshot actually restores</div>
              )}
              <Btn
                variant="primary"
                disabled={busy || s.snapshotCount === 0}
                onClick={() => void testRestore()}
                style={{ marginTop: 8 }}
              >
                {busy ? "Testing…" : "Test restore now"}
              </Btn>
              {s.snapshotCount === 0 && (
                <div className="muted" style={{ fontSize: 12, marginTop: 6 }}>
                  No snapshots yet — back up first.
                </div>
              )}
            </div>
            <div className={`durability-card ${s.offsiteDue ? "due" : ""}`}>
              <div className="muted" style={{ fontSize: 12 }}>OFF-SITE COPY</div>
              <div style={{ fontSize: 18, fontWeight: 600 }}>
                {ago(s.daysSinceOffsite, s.lastOffsiteCopyAt)}
              </div>
              {s.offsiteDue && (
                <div className="due-flag">refresh your external / off-site drive</div>
              )}
              <Btn variant="subtle" onClick={() => void markOffsite()} style={{ marginTop: 8 }}>
                I refreshed my off-site copy
              </Btn>
            </div>
          </div>
          {lastTest && (
            <div className="row" style={{ marginTop: 12, gap: 8, alignItems: "center" }}>
              <Pill tone={lastTest.integrityOk ? "accent" : undefined}>
                {lastTest.integrityOk ? "integrity ok" : "integrity FAILED"}
              </Pill>
              <span className="muted" style={{ fontSize: 12 }}>
                Tested {lastTest.snapshotTier} snapshot {lastTest.snapshotName} — {lastTest.tracks}{" "}
                tracks, {lastTest.cards} cards, {lastTest.notes} notes
              </span>
            </div>
          )}
        </>
      )}
    </Panel>
  );
}

// Curriculum file → resource auto-linker: scan a folder (dry-run), review the
// proposed matches, apply the approved ones. Files stay in place (linked by path).
function LibraryLinker({ onApplied }: { onApplied: () => void }) {
  const toast = useToast();
  const [scan, setScan] = useState<LinkScan | null>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);

  const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;

  const runScan = async () => {
    try {
      const root = await open({ directory: true, multiple: false });
      if (typeof root !== "string") return;
      setBusy(true);
      const result = await api.scanLibrary(root);
      setScan(result);
      // Default-check confident matches (ISBN / title+author) that aren't already
      // linked; leave bare-title matches for the user to opt into.
      const def = new Set<number>();
      for (const p of result.proposals) {
        if (!p.alreadyLinked && p.method !== "title") def.add(p.resourceId);
      }
      setSelected(def);
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  const toggle = (id: number) =>
    setSelected((prev) => {
      const n = new Set(prev);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });

  const apply = async () => {
    if (!scan) return;
    const links = scan.proposals
      .filter((p) => selected.has(p.resourceId))
      .map((p) => ({ resourceId: p.resourceId, filePath: p.filePath }));
    if (links.length === 0) {
      toast("Nothing selected", true);
      return;
    }
    setBusy(true);
    try {
      const n = await api.applyLinks(links);
      toast(`Linked ${n} file${n === 1 ? "" : "s"}`);
      setScan(null);
      setSelected(new Set());
      onApplied();
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel
      title="Link curriculum files"
      action={
        <Btn variant="subtle" disabled={busy} onClick={() => void runScan()}>
          {busy && !scan ? "Scanning…" : "Scan a folder…"}
        </Btn>
      }
    >
      <p className="dim" style={{ marginTop: 0 }}>
        Match document files (EPUB / PDF / …) to seeded resources by ISBN or title and attach them by
        path. Files stay where they are — nothing is copied into the vault or committed. Dry-run:
        review the proposals before applying.
      </p>
      {scan && (
        <>
          <div className="muted" style={{ fontSize: 12, marginBottom: 8 }}>
            {scan.proposals.length} match{scan.proposals.length === 1 ? "" : "es"} · {scan.filesScanned}{" "}
            files scanned · {scan.unmatchedResources} resources unmatched · {selected.size} selected
          </div>
          {scan.proposals.length === 0 ? (
            <Empty>No matches in that folder.</Empty>
          ) : (
            <div className="list" style={{ maxHeight: "46vh", overflowY: "auto" }}>
              {scan.proposals.map((p) => (
                <label
                  key={p.resourceId}
                  className="list-item"
                  style={{ cursor: "pointer", alignItems: "flex-start" }}
                >
                  <input
                    type="checkbox"
                    checked={selected.has(p.resourceId)}
                    onChange={() => toggle(p.resourceId)}
                    style={{ width: "auto", marginTop: 3 }}
                  />
                  <div className="grow">
                    <div className="title truncate">
                      {p.resourceTitle}
                      {p.alreadyLinked && (
                        <span className="muted" style={{ fontSize: 11 }}> · already linked</span>
                      )}
                    </div>
                    <div className="sub truncate">
                      {p.trackName ? `${p.trackName} · ` : ""}→ {baseName(p.filePath)}
                    </div>
                  </div>
                  <Pill tone={p.format === "epub" ? "accent" : undefined}>{p.format}</Pill>
                  <Pill tone={p.method === "isbn" ? "accent" : undefined}>{p.method}</Pill>
                </label>
              ))}
            </div>
          )}
          <div className="row" style={{ marginTop: 12 }}>
            <Btn variant="primary" disabled={busy || selected.size === 0} onClick={() => void apply()}>
              Apply {selected.size} link{selected.size === 1 ? "" : "s"}
            </Btn>
            <Btn
              variant="ghost"
              onClick={() => {
                setScan(null);
                setSelected(new Set());
              }}
            >
              Cancel
            </Btn>
          </div>
        </>
      )}
    </Panel>
  );
}

function Scheduling({ current, onSaved }: { current: SettingsT; onSaved: () => void }) {
  const toast = useToast();
  const [retention, setRetention] = useState(String(current.requestRetention));
  const [newPerDay, setNewPerDay] = useState(String(current.newCardsPerDay));
  const [timebox, setTimebox] = useState(String(current.reviewTimeboxMin));
  const [interleave, setInterleave] = useState(current.interleaveReviews);
  const [leechAt, setLeechAt] = useState(String(current.leechLapseThreshold));
  const [ladderAt, setLadderAt] = useState(String(current.ladderUnlockStability));
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setRetention(String(current.requestRetention));
    setNewPerDay(String(current.newCardsPerDay));
    setTimebox(String(current.reviewTimeboxMin));
    setInterleave(current.interleaveReviews);
    setLeechAt(String(current.leechLapseThreshold));
    setLadderAt(String(current.ladderUnlockStability));
  }, [current]);

  const save = async () => {
    setBusy(true);
    try {
      await api.updateSettings({
        requestRetention: Number(retention),
        newCardsPerDay: Number(newPerDay),
        reviewTimeboxMin: Number(timebox),
        interleaveReviews: interleave,
        leechLapseThreshold: Number(leechAt),
        ladderUnlockStability: Number(ladderAt),
      });
      toast("Settings saved");
      onSaved();
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel
      title="Review tuning"
      action={
        <Btn variant="primary" disabled={busy} onClick={() => void save()}>
          Save
        </Btn>
      }
    >
      <div className="grid grid-3">
        <Field label="Target retention" hint="0.80–0.95 · default 0.90">
          <input
            type="number"
            step="0.01"
            min="0.7"
            max="0.99"
            value={retention}
            onChange={(e) => setRetention(e.target.value)}
          />
        </Field>
        <Field label="New cards / day" hint="the single throttle · start ~10">
          <input type="number" min="0" value={newPerDay} onChange={(e) => setNewPerDay(e.target.value)} />
        </Field>
        <Field label="Review time-box (min)" hint="cap by time, not count">
          <input type="number" min="1" value={timebox} onChange={(e) => setTimebox(e.target.value)} />
        </Field>
        <Field label="Leech threshold (lapses)" hint="failures before auto-suspend · default 8">
          <input type="number" min="2" max="99" value={leechAt} onChange={(e) => setLeechAt(e.target.value)} />
        </Field>
        <Field label="Ladder unlock (days)" hint="sibling stability that unlocks production · default 21">
          <input type="number" min="1" max="365" value={ladderAt} onChange={(e) => setLadderAt(e.target.value)} />
        </Field>
      </div>
      <label className="row" style={{ marginTop: 6, cursor: "pointer", gap: 8 }}>
        <input
          type="checkbox"
          checked={interleave}
          onChange={(e) => setInterleave(e.target.checked)}
          style={{ width: "auto" }}
        />
        <span>
          Interleave reviews
          <span className="muted" style={{ fontSize: 12, marginLeft: 8 }}>
            mix decks/skills within a session instead of strict soonest-due
          </span>
        </span>
      </label>
    </Panel>
  );
}

// Chapter tag mapping (v1.7 CR-8): apply a private CSV of `card-key,tag` lines
// (e.g. g26,bbg-ch4) so the vocab_batch chapter gate has tags to act on. The
// mapping file stays out of the repo — textbook chapter lists are a
// copyrighted compilation; applying one to your own vault is fine.
function TagMapping() {
  const toast = useToast();
  const [busy, setBusy] = useState(false);

  const pick = async () => {
    const path = await open({
      multiple: false,
      filters: [{ name: "Tag mapping (CSV)", extensions: ["csv", "txt"] }],
    });
    if (typeof path !== "string") return;
    setBusy(true);
    try {
      const r = await api.applyTagMapping(path);
      toast(
        `Tag mapping: ${r.applied} card(s) tagged from ${r.lines} line(s)` +
          (r.missing > 0 ? `; ${r.missing} key(s) not found` : ""),
      );
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel
      title="Chapter tag mapping"
      action={
        <Btn disabled={busy} onClick={() => void pick()}>
          Apply mapping file…
        </Btn>
      }
    >
      <div className="muted" style={{ fontSize: 13 }}>
        A CSV of <code>card-key,tag</code> lines (e.g. <code>g26,bbg-ch4</code>) tags pack cards by
        textbook chapter. With a <code>gate</code> on the module's progression rule, new cards are
        then introduced only when their chapter is done or current. Kept out of the repo — apply
        your private mapping here.
      </div>
    </Panel>
  );
}

// Leeches (v1.7 CR-1): cards auto-suspended after repeated failures. They stay
// parked until the user rewrites them (or accepts them back as-is) — endless
// recycling of a failing card is exactly what makes reviews feel futile.
function Leeches() {
  const toast = useToast();
  const leeches = useAsync<LeechCard[]>(() => api.listLeeches(), []);

  const restore = async (id: number) => {
    try {
      await api.unsuspendLeech(id);
      await leeches.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  if (leeches.data && leeches.data.length === 0) return null;

  return (
    <Panel title="Leeches — cards parked after repeated failures">
      {leeches.loading && <Spinner />}
      {leeches.error && <ErrorBanner message={leeches.error} onRetry={leeches.reload} />}
      {leeches.data && (
        <div className="list">
          {leeches.data.map((l) => (
            <div key={l.id} className="list-item" style={{ cursor: "default" }}>
              <div className="grow">
                <div>{l.front ?? l.clozeText ?? `Card ${l.id}`}</div>
                <div className="muted" style={{ fontSize: 12 }}>
                  {l.deckName}
                  {l.clozeIndex !== null && <> · cell {l.clozeIndex}</>} · failed {l.lapses}× over{" "}
                  {l.reps} reviews
                </div>
              </div>
              <Btn onClick={() => void restore(l.id)}>Back into rotation</Btn>
            </div>
          ))}
        </div>
      )}
    </Panel>
  );
}

function Decks() {
  const toast = useToast();
  const decks = useAsync<Deck[]>(() => api.listDecks(), []);
  const modules = useAsync<ModuleBrief[]>(() => api.listModules(), []);
  const [newName, setNewName] = useState("");

  const create = async () => {
    if (!newName.trim()) return;
    try {
      await api.createDeck({ name: newName.trim() });
      setNewName("");
      await decks.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel
      title="Decks — per-deck new-card frequency"
      action={
        <div className="row">
          <input
            type="text"
            placeholder="New deck name"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            style={{ width: 180 }}
          />
          <Btn variant="primary" onClick={() => void create()}>Add</Btn>
        </div>
      }
    >
      {decks.loading && <Spinner />}
      {decks.data && decks.data.length === 0 && <Empty>No decks.</Empty>}
      <div className="list">
        {(decks.data ?? []).map((d) => (
          <DeckRow key={d.id} deck={d} modules={modules.data ?? []} onChanged={() => void decks.reload()} />
        ))}
      </div>
    </Panel>
  );
}

function DeckRow({
  deck,
  modules,
  onChanged,
}: {
  deck: Deck;
  modules: ModuleBrief[];
  onChanged: () => void;
}) {
  const toast = useToast();
  const [name, setName] = useState(deck.name);
  const [npd, setNpd] = useState(deck.newPerDay?.toString() ?? "");

  useEffect(() => {
    setName(deck.name);
    setNpd(deck.newPerDay?.toString() ?? "");
  }, [deck.name, deck.newPerDay]);

  const save = async (patch: { name?: string; newPerDay?: number | null; moduleId?: number | null }) => {
    try {
      await api.updateDeck(deck.id, patch);
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const remove = async () => {
    try {
      await api.deleteDeck(deck.id);
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <div className="list-item" style={{ cursor: "default" }}>
      <input
        type="text"
        value={name}
        onChange={(e) => setName(e.target.value)}
        onBlur={() => name.trim() && name !== deck.name && void save({ name: name.trim() })}
        style={{ width: 180 }}
      />
      <input
        type="number"
        min="0"
        placeholder="global"
        title="new cards/day · blank shares the global budget"
        value={npd}
        onChange={(e) => setNpd(e.target.value)}
        onBlur={() => void save({ newPerDay: npd.trim() === "" ? null : Number(npd) })}
        style={{ width: 90 }}
      />
      <select
        value={deck.moduleId ?? ""}
        onChange={(e) => void save({ moduleId: e.target.value === "" ? null : Number(e.target.value) })}
        style={{ width: 220 }}
      >
        <option value="">— no module —</option>
        {modules.map((m) => (
          <option key={m.id} value={m.id}>
            {m.trackName} · {m.name}
          </option>
        ))}
      </select>
      <Btn variant="danger" onClick={() => void remove()}>Delete</Btn>
    </div>
  );
}
