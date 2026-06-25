import { useEffect, useState } from "react";
import * as api from "../api";
import type { Deck, Note, NoteDetail, Resource, Track } from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Btn, Empty, ErrorBanner, Field, Panel, Pill, Spinner } from "../components/ui";

const ACQUIRE = ["to-acquire", "owned", "reading", "finished"];

export default function Library() {
  const [tab, setTab] = useState<"reading" | "notes">("reading");
  return (
    <>
      <div className="content-head">
        <div>
          <h1>Library</h1>
          <div className="subtitle">Reading, highlights, and the knowledge base.</div>
        </div>
        <div className="row">
          <Btn variant={tab === "reading" ? "primary" : "ghost"} onClick={() => setTab("reading")}>
            Reading
          </Btn>
          <Btn variant={tab === "notes" ? "primary" : "ghost"} onClick={() => setTab("notes")}>
            Notes
          </Btn>
        </div>
      </div>
      {tab === "reading" ? <Reading /> : <Notes />}
    </>
  );
}

function Reading() {
  const toast = useToast();
  const tracks = useAsync(() => api.listTracks(), []);
  const [trackId, setTrackId] = useState<number | "all">("all");
  const resources = useAsync<Resource[]>(
    () => api.listResources(trackId === "all" ? undefined : trackId),
    [trackId],
  );

  const setStatus = async (id: number, status: string) => {
    try {
      await api.setResourceStatus(id, status);
      void resources.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel
      title="Resources"
      action={
        <select
          value={trackId}
          onChange={(e) => setTrackId(e.target.value === "all" ? "all" : Number(e.target.value))}
          style={{ width: 220 }}
        >
          <option value="all">All tracks</option>
          {(tracks.data ?? []).map((t: Track) => (
            <option key={t.id} value={t.id}>
              {t.name}
            </option>
          ))}
        </select>
      }
    >
      {resources.loading && <Spinner />}
      {resources.error && <ErrorBanner message={resources.error} onRetry={resources.reload} />}
      {resources.data && resources.data.length === 0 && <Empty>No resources.</Empty>}
      {resources.data && (
        <div className="list">
          {resources.data.map((r) => (
            <div key={r.id} className="list-item">
              <div className="grow">
                <div className="title">
                  {r.title}
                  {r.publicDomain && (
                    <Pill tone="accent" >
                      <span style={{ marginLeft: 6 }}>public domain</span>
                    </Pill>
                  )}
                </div>
                <div className="sub truncate">
                  {[r.author, r.translator && `tr. ${r.translator}`, r.edition, r.isbn]
                    .filter(Boolean)
                    .join(" · ")}
                </div>
              </div>
              <select
                value={r.acquireStatus}
                onChange={(e) => void setStatus(r.id, e.target.value)}
                style={{ width: 130 }}
              >
                {ACQUIRE.map((s) => (
                  <option key={s} value={s}>
                    {s}
                  </option>
                ))}
              </select>
            </div>
          ))}
        </div>
      )}
    </Panel>
  );
}

function Notes() {
  const toast = useToast();
  const notes = useAsync<Note[]>(() => api.listNotes(), []);
  const decks = useAsync<Deck[]>(() => api.listDecks(), []);
  const [selected, setSelected] = useState<number | null>(null);
  const [detail, setDetail] = useState<NoteDetail | null>(null);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [deckId, setDeckId] = useState<number | "">("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (selected === null) {
      setDetail(null);
      return;
    }
    api
      .getNote(selected)
      .then((d) => {
        setDetail(d);
        setTitle(d.note.title ?? "");
        setBody(d.body);
      })
      .catch((e) => toast(getErrorMessage(e), true));
  }, [selected, toast]);

  const create = async () => {
    try {
      const n = await api.createNote({ title: "Untitled" });
      await notes.reload();
      setSelected(n.id);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const save = async () => {
    if (selected === null) return;
    setBusy(true);
    try {
      await api.saveNote({ id: selected, title, body });
      await notes.reload();
      toast("Note saved");
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (selected === null) return;
    try {
      await api.deleteNote(selected);
      setSelected(null);
      await notes.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const makeCard = async () => {
    if (selected === null || deckId === "") return;
    try {
      await api.noteToCard({ noteId: selected, deckId: Number(deckId) });
      toast("Card created from note");
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <div className="tracklist-cols">
      <Panel
        title="Notes"
        action={
          <Btn variant="primary" onClick={() => void create()}>
            + New
          </Btn>
        }
      >
        {notes.loading && <Spinner />}
        {notes.data && notes.data.length === 0 && <Empty>No notes yet.</Empty>}
        <div className="list">
          {(notes.data ?? []).map((n) => (
            <div
              key={n.id}
              className={`list-item ${selected === n.id ? "selected" : ""}`}
              onClick={() => setSelected(n.id)}
            >
              <span className="dot" />
              <div className="grow">
                <div className="title truncate">{n.title ?? "Untitled"}</div>
                <div className="sub">{n.noteType}</div>
              </div>
            </div>
          ))}
        </div>
      </Panel>

      {selected === null ? (
        <Panel>
          <Empty>Select or create a note. Use [[Title]] to link notes.</Empty>
        </Panel>
      ) : (
        <Panel
          title="Edit note"
          action={
            <div className="row">
              <Btn variant="ghost" onClick={() => void remove()}>
                Delete
              </Btn>
              <Btn variant="primary" disabled={busy} onClick={() => void save()}>
                Save
              </Btn>
            </div>
          }
        >
          <Field label="Title">
            <input type="text" value={title} onChange={(e) => setTitle(e.target.value)} />
          </Field>
          <Field label="Body (Markdown · [[wikilinks]])">
            <textarea value={body} onChange={(e) => setBody(e.target.value)} rows={12} />
          </Field>

          <div className="row" style={{ marginTop: 6 }}>
            <select
              value={deckId}
              onChange={(e) => setDeckId(e.target.value === "" ? "" : Number(e.target.value))}
              style={{ width: 220 }}
            >
              <option value="">Deck for Note → Card…</option>
              {(decks.data ?? []).map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}
                </option>
              ))}
            </select>
            <Btn variant="subtle" disabled={deckId === ""} onClick={() => void makeCard()}>
              Note → Card
            </Btn>
          </div>

          {detail && detail.backlinks.length > 0 && (
            <div style={{ marginTop: 16 }}>
              <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>
                BACKLINKS
              </div>
              <div className="row row-wrap">
                {detail.backlinks.map((b) => (
                  <Pill key={b.noteId}>{b.title ?? "Untitled"}</Pill>
                ))}
              </div>
            </div>
          )}
        </Panel>
      )}
    </div>
  );
}
