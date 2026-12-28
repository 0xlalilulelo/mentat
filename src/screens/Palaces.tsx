import { useEffect, useRef, useState } from "react";
import * as api from "../api";
import type { MemoryPalace } from "../api/types";
import { STATE_LABEL } from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Btn, Empty, ErrorBanner, Field, Panel, Pill, Spinner } from "../components/ui";
import { Guide, type GuideStep } from "../components/Guide";
import { confirmAction } from "../lib/confirm";

// Generic engine explainer (no subject knowledge — PRD §11.1). Loci → placed
// items → palace-deck cards on the FSRS schedule.
const PALACE_GUIDE: GuideStep[] = [
  {
    title: "Create a palace and name its route",
    body: "Pick a place you know by heart — your home, a walk, a building. Add it with the field above, then open it and describe the route (the order you walk it, e.g. front door → hallway → kitchen).",
  },
  {
    title: "Add loci and place an item at each",
    body: "A locus is one stop on the route. Add a locus for every stop, then place the item you want to recall there. Use ↑ ↓ to keep the stops in walking order; an empty locus is just a waypoint.",
  },
  {
    title: "Save the route to schedule it",
    body: "Saving turns each placed item into a review card in this palace's own deck. The locus becomes the prompt (front); the item becomes the answer (back).",
  },
  {
    title: "Drill it in your normal Review",
    body: "Placed items surface in the ordinary Review session on the FSRS schedule — there is no separate palace drill. Walk the route in your head, then grade how well each item came back.",
  },
];

// One editable locus row. `uid` is a stable React key so reorder/remove don't
// misalign input state with rows; `cardId` is preserved so saving keeps FSRS state.
interface LocusRow {
  uid: number;
  locus: string;
  item: string;
  cardId: number | null;
  cardState: number | null;
  due: string | null;
}

export default function Palaces() {
  const palaces = useAsync<MemoryPalace[]>(() => api.listPalaces(), []);
  const [selected, setSelected] = useState<number | null>(null);
  const [newName, setNewName] = useState("");
  const toast = useToast();

  const create = async () => {
    if (!newName.trim()) return;
    try {
      const p = await api.createPalace({ name: newName.trim() });
      setNewName("");
      await palaces.reload();
      setSelected(p.id);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const current = palaces.data?.find((p) => p.id === selected) ?? null;

  return (
    <>
      <div className="content-head">
        <div>
          <h1>Memory Palaces</h1>
          <div className="subtitle">
            A route of loci with placed items — reviewed on the FSRS schedule.
          </div>
        </div>
      </div>

      {palaces.data && (
        <Guide
          title="How memory palaces work"
          intro="A memory palace is a route of familiar places (loci) with something placed at each one. Mentat turns every placed item into a spaced-repetition card, so the whole route is rehearsed on the same FSRS schedule as the rest of your reviews."
          steps={PALACE_GUIDE}
          note="Editing a saved route preserves each item's review history; clearing an item removes its card. The “N due” pill on a palace counts its placed items that are due now."
          defaultOpen={palaces.data.length === 0}
          storageKey="guide.palaces"
        />
      )}

      <div className="tracklist-cols">
        <Panel
          title={`Palaces · ${palaces.data?.length ?? 0}`}
          action={
            <div className="row">
              <input
                type="text"
                placeholder="New palace"
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                style={{ width: 150 }}
              />
              <Btn variant="primary" onClick={() => void create()}>
                Add
              </Btn>
            </div>
          }
        >
          {palaces.loading && <Spinner />}
          {palaces.error && <ErrorBanner message={palaces.error} onRetry={palaces.reload} />}
          {palaces.data && palaces.data.length === 0 && (
            <Empty>No palaces yet. Build a route, place items, review them.</Empty>
          )}
          <div className="list">
            {(palaces.data ?? []).map((p) => (
              <div
                key={p.id}
                className={`list-item ${selected === p.id ? "selected" : ""}`}
                onClick={() => setSelected(p.id)}
              >
                <div className="grow">
                  <div className="title truncate">{p.name}</div>
                  <div className="sub">{p.loci.length} loci</div>
                </div>
                {p.dueCount > 0 && <Pill tone="active">{p.dueCount} due</Pill>}
              </div>
            ))}
          </div>
        </Panel>

        {current ? (
          <PalaceDetail
            key={current.id}
            palace={current}
            onChanged={() => void palaces.reload()}
            onDeleted={() => {
              setSelected(null);
              void palaces.reload();
            }}
          />
        ) : (
          <Panel>
            <Empty>Select or create a palace.</Empty>
          </Panel>
        )}
      </div>
    </>
  );
}

function PalaceDetail({
  palace,
  onChanged,
  onDeleted,
}: {
  palace: MemoryPalace;
  onChanged: () => void;
  onDeleted: () => void;
}) {
  const toast = useToast();
  const [name, setName] = useState(palace.name);
  const [route, setRoute] = useState(palace.route ?? "");
  const [rows, setRows] = useState<LocusRow[]>([]);
  const [busy, setBusy] = useState(false);
  const nextUid = useRef(0);

  useEffect(() => {
    setName(palace.name);
    setRoute(palace.route ?? "");
    nextUid.current = palace.loci.length;
    setRows(
      palace.loci.map((l, i) => ({
        uid: i,
        locus: l.locus,
        item: l.item ?? "",
        cardId: l.cardId,
        cardState: l.cardState,
        due: l.due,
      })),
    );
  }, [palace]);

  const setRow = (i: number, patch: Partial<LocusRow>) =>
    setRows((prev) => prev.map((r, j) => (j === i ? { ...r, ...patch } : r)));

  const addRow = () =>
    setRows((prev) => [
      ...prev,
      { uid: nextUid.current++, locus: "", item: "", cardId: null, cardState: null, due: null },
    ]);

  const removeRow = (i: number) => setRows((prev) => prev.filter((_, j) => j !== i));

  const move = (i: number, dir: -1 | 1) => {
    const j = i + dir;
    if (j < 0 || j >= rows.length) return;
    setRows((prev) => {
      const next = [...prev];
      [next[i], next[j]] = [next[j], next[i]];
      return next;
    });
  };

  const saveMeta = async () => {
    try {
      await api.updatePalace(palace.id, { name: name.trim() || palace.name, route: route || null });
      toast("Palace saved");
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const saveLoci = async () => {
    setBusy(true);
    try {
      await api.setPalaceLoci(
        palace.id,
        rows
          .filter((r) => r.locus.trim() !== "")
          .map((r) => ({
            locus: r.locus.trim(),
            item: r.item.trim() || null,
            cardId: r.cardId,
          })),
      );
      toast("Route saved — placed items are now scheduled");
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!(await confirmAction(`Delete palace "${palace.name}" and its review items?`))) return;
    try {
      await api.deletePalace(palace.id);
      onDeleted();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel
      title={palace.name}
      action={
        <div className="row">
          {palace.dueCount > 0 && <Pill tone="active">{palace.dueCount} due in Review</Pill>}
          <Btn variant="danger" onClick={() => void remove()}>
            Delete
          </Btn>
        </div>
      }
    >
      <div className="grid grid-2">
        <Field label="Name">
          <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label="Route" hint="the journey through your palace">
          <input
            type="text"
            value={route}
            onChange={(e) => setRoute(e.target.value)}
            placeholder="e.g. front door → hallway → kitchen…"
          />
        </Field>
      </div>
      <div className="row" style={{ marginBottom: 16 }}>
        <Btn variant="subtle" onClick={() => void saveMeta()}>
          Save details
        </Btn>
      </div>

      <div className="row spread" style={{ marginBottom: 6 }}>
        <div className="muted" style={{ fontSize: 12 }}>
          LOCI · place an item at each stop to make it a review card
        </div>
        <Btn variant="ghost" onClick={addRow}>
          + Locus
        </Btn>
      </div>

      {rows.length === 0 && <Empty>No loci yet. Add the first stop on your route.</Empty>}
      <div className="list">
        {rows.map((r, i) => (
          <div key={r.uid} className="palace-locus">
            <span className="locus-num">{i + 1}</span>
            <input
              type="text"
              placeholder="Locus (a place on the route)"
              value={r.locus}
              onChange={(e) => setRow(i, { locus: e.target.value })}
            />
            <input
              type="text"
              placeholder="Placed item (what you recall here)"
              value={r.item}
              onChange={(e) => setRow(i, { item: e.target.value })}
            />
            {r.cardId != null && r.cardState != null && (
              <Pill tone={r.cardState === 0 ? undefined : "done"}>
                {STATE_LABEL[r.cardState] ?? "card"}
              </Pill>
            )}
            <Btn variant="ghost" disabled={i === 0} onClick={() => move(i, -1)}>
              ↑
            </Btn>
            <Btn variant="ghost" disabled={i === rows.length - 1} onClick={() => move(i, 1)}>
              ↓
            </Btn>
            <Btn variant="danger" onClick={() => removeRow(i)}>
              ×
            </Btn>
          </div>
        ))}
      </div>

      <div className="row" style={{ marginTop: 14 }}>
        <Btn variant="primary" disabled={busy} onClick={() => void saveLoci()}>
          Save route
        </Btn>
        <span className="muted" style={{ fontSize: 12 }}>
          Placed items review through the normal queue on the Review screen.
        </span>
      </div>
    </Panel>
  );
}
