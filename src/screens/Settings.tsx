import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "../api";
import type {
  BundledPack,
  CurriculumStats,
  Deck,
  DurabilityStatus,
  LinkScan,
  ModuleBrief,
  PackImportReport,
  RestoreTestResult,
  Settings as SettingsT,
  SnapshotInfo,
  VaultInfo,
} from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Btn, Empty, ErrorBanner, Field, Panel, Pill, Spinner, Stat } from "../components/ui";

function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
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

      <CardPacks onImported={() => void stats.reload()} />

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
                    if (!window.confirm("Restore this snapshot? A safety backup is taken first.")) return;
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
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setRetention(String(current.requestRetention));
    setNewPerDay(String(current.newCardsPerDay));
    setTimebox(String(current.reviewTimeboxMin));
    setInterleave(current.interleaveReviews);
  }, [current]);

  const save = async () => {
    setBusy(true);
    try {
      await api.updateSettings({
        requestRetention: Number(retention),
        newCardsPerDay: Number(newPerDay),
        reviewTimeboxMin: Number(timebox),
        interleaveReviews: interleave,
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
