import { useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, MouseEvent as ReactMouseEvent } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
// The reader dispatches to epub.js / pdf.js, each in its own lazy chunk, so the
// initial bundle stays lean and only the format you open is fetched.
import { Reader, isReadable } from "../components/Reader";
import { DOCUMENT_EXTENSIONS } from "../lib/documents";
import * as api from "../api";
import type {
  Deck,
  Graph,
  Highlight,
  ModuleBrief,
  Note,
  NoteDetail,
  OcclusionBrief,
  OcclusionRegion,
  ReadingExtract,
  ReadingSource,
  Resource,
  Tag,
  ThemeWorkspace,
  Track,
} from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { TagEditor } from "../components/TagEditor";
import { GraphView } from "../components/GraphView";
import { Btn, Empty, ErrorBanner, Field, Panel, Pill, Spinner } from "../components/ui";
import { confirmAction } from "../lib/confirm";
import { canSaveDraft, isDraftDirty, type LoadedNote } from "../lib/noteDraft";
import { confirmLeave, setUnsaved } from "../lib/unsavedGuard";

const ACQUIRE = ["to-acquire", "owned", "reading", "finished"];

export type LibTab = "reading" | "notes" | "incremental" | "occlusion" | "themes";

export default function Library({ focus }: { focus?: { tab: LibTab; id?: number } }) {
  const [tab, setTab] = useState<LibTab>(focus?.tab ?? "reading");
  // Deep-link target from global search (a note/resource id to preselect).
  const [focusId, setFocusId] = useState<number | undefined>(focus?.id);
  useEffect(() => {
    if (focus) {
      setTab(focus.tab);
      setFocusId(focus.id);
    }
  }, [focus]);

  const tabs: { id: LibTab; label: string }[] = [
    { id: "reading", label: "Reading" },
    { id: "notes", label: "Notes" },
    { id: "incremental", label: "Incremental" },
    { id: "occlusion", label: "Occlusion" },
    { id: "themes", label: "Themes" },
  ];
  return (
    <>
      <div className="content-head">
        <div>
          <h1>Library</h1>
          <div className="subtitle">Reading, highlights, the knowledge base, and synthesis.</div>
        </div>
        <div className="row">
          {tabs.map((t) => (
            <Btn
              key={t.id}
              variant={tab === t.id ? "primary" : "ghost"}
              onClick={async () => {
                if (t.id !== tab && (await confirmLeave())) setTab(t.id);
              }}
            >
              {t.label}
            </Btn>
          ))}
        </div>
      </div>
      {tab === "reading" && <Reading focusId={tab === "reading" ? focusId : undefined} />}
      {tab === "notes" && <Notes focusId={tab === "notes" ? focusId : undefined} />}
      {tab === "incremental" && <Incremental />}
      {tab === "occlusion" && <Occlusion />}
      {tab === "themes" && <Themes />}
    </>
  );
}

// ---- Reading (resources + highlights) -------------------------------------

function Reading({ focusId }: { focusId?: number }) {
  const toast = useToast();
  const tracks = useAsync(() => api.listTracks(), []);
  const [trackId, setTrackId] = useState<number | "all">("all");
  const resources = useAsync<Resource[]>(
    () => api.listResources(trackId === "all" ? undefined : trackId),
    [trackId],
  );
  const [selected, setSelected] = useState<number | null>(focusId ?? null);
  const [reader, setReader] = useState<Resource | null>(null);

  // Honour a deep-link target from global search.
  useEffect(() => {
    if (focusId != null) setSelected(focusId);
  }, [focusId]);

  const setStatus = async (id: number, status: string) => {
    try {
      await api.setResourceStatus(id, status);
      void resources.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const current = resources.data?.find((r) => r.id === selected) ?? null;

  return (
    <>
    <div className="tracklist-cols">
      <Panel
        title="Resources"
        action={
          <select
            value={trackId}
            onChange={(e) => setTrackId(e.target.value === "all" ? "all" : Number(e.target.value))}
            style={{ width: 180 }}
          >
            <option value="all">All tracks</option>
            {(tracks.data ?? []).map((t: Track) => (
              <option key={t.id} value={t.id}>{t.name}</option>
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
              <div
                key={r.id}
                className={`list-item ${selected === r.id ? "selected" : ""}`}
                onClick={() => setSelected(r.id)}
              >
                <div className="grow">
                  <div className="title truncate">
                    {r.title}
                    {r.publicDomain && <Pill tone="accent">public domain</Pill>}
                  </div>
                  <div className="sub truncate">
                    {[r.author, r.translator && `tr. ${r.translator}`, r.edition]
                      .filter(Boolean)
                      .join(" · ")}
                  </div>
                </div>
                <select
                  value={r.acquireStatus}
                  onClick={(e) => e.stopPropagation()}
                  onChange={(e) => void setStatus(r.id, e.target.value)}
                  style={{ width: 120 }}
                >
                  {ACQUIRE.map((s) => (
                    <option key={s} value={s}>{s}</option>
                  ))}
                </select>
              </div>
            ))}
          </div>
        )}
      </Panel>

      {current ? (
        <ResourceDetail
          resource={current}
          onChanged={() => void resources.reload()}
          onRead={setReader}
        />
      ) : (
        <Panel>
          <Empty>Select a resource to capture highlights.</Empty>
        </Panel>
      )}
    </div>
    {reader && (
      <Reader
        resource={reader}
        onClose={() => {
          setReader(null);
          void resources.reload();
        }}
      />
    )}
    </>
  );
}

function ResourceDetail({
  resource,
  onChanged,
  onRead,
}: {
  resource: Resource;
  onChanged: () => void;
  onRead: (r: Resource) => void;
}) {
  const readable = isReadable(resource.filePath); // EPUB or PDF → in-app reader
  const toast = useToast();
  const decks = useAsync<Deck[]>(() => api.listDecks(), []);
  const highlights = useAsync<Highlight[]>(() => api.listHighlights(resource.id), [resource.id]);
  const [quote, setQuote] = useState("");
  const [location, setLocation] = useState("");
  const [hlNote, setHlNote] = useState("");
  const [deckId, setDeckId] = useState<number | "">("");
  const [freq, setFreq] = useState(resource.resurfaceEveryDays?.toString() ?? "");

  useEffect(() => {
    setFreq(resource.resurfaceEveryDays?.toString() ?? "");
  }, [resource.id, resource.resurfaceEveryDays]);

  const add = async () => {
    if (!quote.trim()) return;
    try {
      await api.createHighlight({
        resourceId: resource.id,
        quote: quote.trim(),
        location: location.trim() || undefined,
        note: hlNote.trim() || undefined,
      });
      setQuote("");
      setLocation("");
      setHlNote("");
      void highlights.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const saveFreq = async () => {
    const n = freq.trim() === "" ? null : Number(freq);
    try {
      await api.setResourceResurface(resource.id, n);
      toast("Resurfacing frequency saved");
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const makeCard = async (id: number) => {
    if (deckId === "") {
      toast("Pick a deck first", true);
      return;
    }
    try {
      await api.highlightToCard(id, Number(deckId));
      toast("Card created from highlight");
      void highlights.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const toggleProcessed = async (h: Highlight) => {
    try {
      await api.setHighlightProcessed(h.id, !h.processed);
      void highlights.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const remove = async (id: number) => {
    try {
      await api.deleteHighlight(id);
      void highlights.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  // Attach / open / reveal the resource's document file. Files are referenced by
  // path (not copied into the vault) — see docs/curriculum-materials.md.
  const attachFile = async () => {
    try {
      const picked = await openDialog({
        multiple: false,
        directory: false,
        // Documents only: the Rust side refuses anything else, because an
        // attached file is later handed to the operating system to open.
        filters: [{ name: "Documents", extensions: [...DOCUMENT_EXTENSIONS] }],
      });
      if (typeof picked !== "string") return; // cancelled
      await api.setResourceFile(resource.id, picked);
      toast("Document attached");
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const openFile = async () => {
    if (!resource.filePath) return;
    try {
      await openPath(resource.filePath);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const revealFile = async () => {
    if (!resource.filePath) return;
    try {
      await revealItemInDir(resource.filePath);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const detachFile = async () => {
    try {
      await api.setResourceFile(resource.id, null);
      toast("Document detached");
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel
      title={resource.title}
      action={
        <select
          value={deckId}
          onChange={(e) => setDeckId(e.target.value === "" ? "" : Number(e.target.value))}
          style={{ width: 200 }}
        >
          <option value="">Deck for → Card…</option>
          {(decks.data ?? []).map((d) => (
            <option key={d.id} value={d.id}>{d.name}</option>
          ))}
        </select>
      }
    >
      <div className="sub muted" style={{ marginBottom: 12 }}>
        {[resource.author, resource.translator && `tr. ${resource.translator}`, resource.isbn]
          .filter(Boolean)
          .join(" · ")}
      </div>

      <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>DOCUMENT</div>
      {resource.filePath ? (
        <div style={{ marginBottom: 16 }}>
          <div className="row spread">
            <span className="mono dim truncate" title={resource.filePath} style={{ flex: 1 }}>
              {resource.filePath}
            </span>
            <div className="row">
              {readable && (
                <Btn variant="primary" onClick={() => onRead(resource)}>
                  {resource.readPercent && resource.readPercent > 0 ? "Resume" : "Read"}
                </Btn>
              )}
              <Btn variant={readable ? "subtle" : "primary"} onClick={() => void openFile()}>
                Open
              </Btn>
              <Btn variant="subtle" onClick={() => void revealFile()}>Reveal</Btn>
              <Btn variant="ghost" onClick={() => void detachFile()}>Detach</Btn>
            </div>
          </div>
          {readable && resource.readPercent != null && resource.readPercent > 0 && (
            <div className="row" style={{ marginTop: 8, gap: 8 }}>
              <div className="read-bar">
                <span style={{ width: `${Math.min(100, Math.round(resource.readPercent))}%` }} />
              </div>
              <span className="muted" style={{ fontSize: 11 }}>
                {Math.round(resource.readPercent)}%
              </span>
            </div>
          )}
        </div>
      ) : (
        <div className="row" style={{ marginBottom: 16 }}>
          <span className="muted" style={{ fontSize: 13 }}>No file linked.</span>
          <Btn variant="subtle" onClick={() => void attachFile()}>Attach file…</Btn>
        </div>
      )}

      <div className="row" style={{ marginBottom: 16 }}>
        <Field label="Resurface every (days)" hint="blank = daily default">
          <input
            type="number"
            min="1"
            value={freq}
            onChange={(e) => setFreq(e.target.value)}
            placeholder="daily"
            style={{ width: 140 }}
          />
        </Field>
        <Btn variant="subtle" onClick={() => void saveFreq()} style={{ alignSelf: "flex-end", marginBottom: 12 }}>
          Save frequency
        </Btn>
      </div>

      <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>CAPTURE HIGHLIGHT</div>
      <Field label="Quote">
        <textarea value={quote} onChange={(e) => setQuote(e.target.value)} rows={2} />
      </Field>
      <div className="row">
        <input
          type="text"
          placeholder="Location (e.g. p. 42)"
          value={location}
          onChange={(e) => setLocation(e.target.value)}
        />
        <input
          type="text"
          placeholder="Your note (optional)"
          value={hlNote}
          onChange={(e) => setHlNote(e.target.value)}
        />
        <Btn variant="primary" onClick={() => void add()}>Add</Btn>
      </div>

      <div className="muted" style={{ fontSize: 12, margin: "16px 0 6px" }}>
        HIGHLIGHTS · {highlights.data?.length ?? 0}
      </div>
      {highlights.loading && <Spinner />}
      {highlights.data && highlights.data.length === 0 && <Empty>No highlights yet.</Empty>}
      <div className="list">
        {(highlights.data ?? []).map((h) => (
          <div key={h.id} className="list-item" style={{ cursor: "default", alignItems: "flex-start" }}>
            <div className="grow">
              <div style={{ whiteSpace: "pre-wrap" }}>{h.quote}</div>
              {h.note && <div className="sub muted">{h.note}</div>}
              <div className="muted" style={{ fontSize: 11 }}>
                {[h.location, h.processed ? "processed" : "unprocessed", h.cardId ? "→ card" : null]
                  .filter(Boolean)
                  .join(" · ")}
              </div>
              <TagEditor entityType="highlight" entityId={h.id} />
            </div>
            <div className="col" style={{ gap: 4 }}>
              <Btn variant="ghost" onClick={() => void makeCard(h.id)}>→ Card</Btn>
              <Btn variant="ghost" onClick={() => void toggleProcessed(h)}>
                {h.processed ? "Unprocess" : "Processed"}
              </Btn>
              <Btn variant="danger" onClick={() => void remove(h.id)}>✕</Btn>
            </div>
          </div>
        ))}
      </div>
    </Panel>
  );
}

// ---- Notes (knowledge base) -----------------------------------------------

function Notes({ focusId }: { focusId?: number }) {
  const toast = useToast();
  const notes = useAsync<Note[]>(() => api.listNotes(), []);
  const decks = useAsync<Deck[]>(() => api.listDecks(), []);
  const modules = useAsync<ModuleBrief[]>(() => api.listModules(), []);
  const allTags = useAsync<Tag[]>(() => api.listTags(), []);
  const [view, setView] = useState<"list" | "graph">("list");
  const [graph, setGraph] = useState<Graph | null>(null);
  const [selected, setSelected] = useState<number | null>(focusId ?? null);

  // Honour a deep-link target from global search.
  useEffect(() => {
    if (focusId != null) setSelected(focusId);
  }, [focusId]);
  const [detail, setDetail] = useState<NoteDetail | null>(null);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  // The note the editor's text was loaded from. Saving always targets this,
  // never just "whatever is selected", so one note's text can't land in another.
  const [loaded, setLoaded] = useState<LoadedNote | null>(null);
  const dirty = isDraftDirty(loaded, { title, body });
  // Tell the rest of the app, so sidebar/tab/search navigation asks first.
  useEffect(() => {
    setUnsaved(dirty ? "this note" : null);
    return () => setUnsaved(null);
  }, [dirty]);
  const [deckId, setDeckId] = useState<number | "">("");
  const [moduleId, setModuleId] = useState<number | "">("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (view !== "graph") return;
    api
      .noteGraph()
      .then(setGraph)
      .catch((e) => toast(getErrorMessage(e), true));
  }, [view, toast]);

  const tagNames = useMemo(() => (allTags.data ?? []).map((t) => t.name), [allTags.data]);

  useEffect(() => {
    // Empty the editor at once: the previous note's text must not sit under the
    // newly selected note while it loads.
    setDetail(null);
    setLoaded(null);
    setTitle("");
    setBody("");
    if (selected === null) return;
    // Ignore a response that arrives after the selection has moved on.
    let current = true;
    api
      .getNote(selected)
      .then((d) => {
        if (!current) return;
        const noteTitle = d.note.title ?? "";
        setDetail(d);
        setTitle(noteTitle);
        setBody(d.body);
        setLoaded({ id: d.note.id, title: noteTitle, body: d.body });
      })
      .catch((e) => {
        if (current) toast(getErrorMessage(e), true);
      });
    return () => {
      current = false;
    };
  }, [selected, toast]);

  // Switch notes, asking first if that would throw away unsaved edits.
  const selectNote = async (id: number | null) => {
    if (id === selected) return;
    if (!(await confirmLeave())) return;
    setSelected(id);
  };

  const create = async () => {
    if (!(await confirmLeave())) return;
    try {
      const n = await api.createNote({ title: "Untitled" });
      await notes.reload();
      setSelected(n.id);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const canSave = canSaveDraft({ selectedId: selected, loaded, busy });
  const save = async () => {
    if (!canSave || loaded === null) return;
    const target = loaded.id;
    const draft = { title, body };
    setBusy(true);
    try {
      await api.saveNote({ id: target, ...draft });
      // Only mark clean if the editor still holds that same note.
      setLoaded((l) => (l && l.id === target ? { id: target, ...draft } : l));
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
    if (!(await confirmAction("Delete this note? This cannot be undone."))) return;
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

  const linkModule = async () => {
    if (selected === null || moduleId === "") return;
    try {
      await api.linkNoteEntity({
        noteId: selected,
        entityType: "module",
        entityId: Number(moduleId),
        linkType: "synthesis",
      });
      toast("Linked as the module's synthesis note");
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <div className="tracklist-cols">
      <Panel
        title="Notes"
        action={
          <div className="row">
            <Btn
              variant={view === "list" ? "subtle" : "ghost"}
              onClick={() => setView("list")}
            >
              List
            </Btn>
            <Btn
              variant={view === "graph" ? "subtle" : "ghost"}
              onClick={() => setView("graph")}
            >
              Graph
            </Btn>
            <Btn variant="primary" onClick={() => void create()}>
              + New
            </Btn>
          </div>
        }
      >
        {view === "graph" ? (
          graph ? (
            <GraphView
              graph={graph}
              layout="network"
              selectedId={selected}
              onSelect={(id) => void selectNote(id)}
              height={420}
            />
          ) : (
            <Spinner />
          )
        ) : (
          <>
            {notes.loading && <Spinner />}
            {notes.data && notes.data.length === 0 && <Empty>No notes yet.</Empty>}
            <div className="list">
              {(notes.data ?? []).map((n) => (
                <div
                  key={n.id}
                  className={`list-item ${selected === n.id ? "selected" : ""}`}
                  onClick={() => void selectNote(n.id)}
                >
                  <span className="dot" />
                  <div className="grow">
                    <div className="title truncate">{n.title ?? "Untitled"}</div>
                    <div className="sub">{n.noteType}</div>
                  </div>
                </div>
              ))}
            </div>
          </>
        )}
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
              <Btn variant="ghost" onClick={() => void remove()}>Delete</Btn>
              <Btn variant="primary" disabled={!canSave} onClick={() => void save()}>
                {dirty ? "Save •" : "Save"}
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
              style={{ width: 180 }}
            >
              <option value="">Deck for Note → Card…</option>
              {(decks.data ?? []).map((d) => (
                <option key={d.id} value={d.id}>{d.name}</option>
              ))}
            </select>
            <Btn variant="subtle" disabled={deckId === ""} onClick={() => void makeCard()}>
              Note → Card
            </Btn>
          </div>

          <div className="row" style={{ marginTop: 6 }}>
            <select
              value={moduleId}
              onChange={(e) => setModuleId(e.target.value === "" ? "" : Number(e.target.value))}
              style={{ width: 180 }}
            >
              <option value="">Link as synthesis for module…</option>
              {(modules.data ?? []).map((m) => (
                <option key={m.id} value={m.id}>
                  {m.trackName} · {m.name}
                </option>
              ))}
            </select>
            <Btn variant="subtle" disabled={moduleId === ""} onClick={() => void linkModule()}>
              Link to module
            </Btn>
          </div>

          <div style={{ marginTop: 16 }}>
            <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>TAGS</div>
            <TagEditor
              entityType="note"
              entityId={selected}
              reloadKey={selected}
              suggestions={tagNames}
              onChanged={() => void allTags.reload()}
            />
          </div>

          {detail && detail.backlinks.length > 0 && (
            <div style={{ marginTop: 16 }}>
              <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>BACKLINKS</div>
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

// ---- Incremental reading (PRD §6.5 [P3]) ----------------------------------

function Incremental() {
  const sources = useAsync<ReadingSource[]>(() => api.listReadingSources(), []);
  const queue = useAsync<ReadingExtract[]>(() => api.readingQueue(20), []);
  const decks = useAsync<Deck[]>(() => api.listDecks(), []);
  const [selected, setSelected] = useState<number | null>(null);

  const reloadAll = () => {
    void sources.reload();
    void queue.reload();
  };

  return (
    <>
      <ReadingQueue
        extracts={queue.data ?? []}
        decks={decks.data ?? []}
        loading={queue.loading}
        onConverted={reloadAll}
      />
      <div className="tracklist-cols">
        <div className="col" style={{ gap: 18 }}>
          <ImportText onImported={(id) => {
            setSelected(id);
            void sources.reload();
          }} />
          <Panel title={`Reading · ${sources.data?.length ?? 0}`}>
            {sources.loading && <Spinner />}
            {sources.data && sources.data.length === 0 && (
              <Empty>Import a long text to start extracting from it.</Empty>
            )}
            <div className="list">
              {(sources.data ?? []).map((s) => (
                <div
                  key={s.resourceId}
                  className={`list-item ${selected === s.resourceId ? "selected" : ""}`}
                  onClick={() => setSelected(s.resourceId)}
                >
                  <div className="grow">
                    <div className="title truncate">{s.title}</div>
                    <div className="sub">
                      {s.extractsTotal} extract{s.extractsTotal === 1 ? "" : "s"}
                      {s.extractsPending > 0 ? ` · ${s.extractsPending} pending` : ""}
                    </div>
                  </div>
                  {!s.hasText && <Pill>catalog</Pill>}
                </div>
              ))}
            </div>
          </Panel>
        </div>
        {selected !== null ? (
          <SourceReader resourceId={selected} onChanged={reloadAll} />
        ) : (
          <Panel>
            <Empty>Select a reading source to read and extract from it.</Empty>
          </Panel>
        )}
      </div>
    </>
  );
}

function ImportText({ onImported }: { onImported: (resourceId: number) => void }) {
  const toast = useToast();
  const [open, setOpen] = useState(false);
  const [title, setTitle] = useState("");
  const [author, setAuthor] = useState("");
  const [body, setBody] = useState("");

  const submit = async () => {
    if (!title.trim() || !body.trim()) {
      toast("Title and text are required", true);
      return;
    }
    try {
      const r = await api.importReadingText({
        title: title.trim(),
        author: author.trim() || undefined,
        body,
      });
      setTitle("");
      setAuthor("");
      setBody("");
      setOpen(false);
      onImported(r.id);
      toast("Imported — extract passages as you read");
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel
      title="Import a long text"
      action={
        <Btn variant={open ? "ghost" : "primary"} onClick={() => setOpen(!open)}>
          {open ? "Cancel" : "Import"}
        </Btn>
      }
    >
      {!open ? (
        <div className="muted" style={{ fontSize: 13 }}>
          Paste a long text; pull passages out as prioritized extracts over time, then turn the
          ripe ones into cloze cards.
        </div>
      ) : (
        <>
          <div className="row">
            <Field label="Title">
              <input type="text" value={title} onChange={(e) => setTitle(e.target.value)} />
            </Field>
            <Field label="Author (optional)">
              <input type="text" value={author} onChange={(e) => setAuthor(e.target.value)} />
            </Field>
          </div>
          <Field label="Text">
            <textarea value={body} onChange={(e) => setBody(e.target.value)} rows={8} />
          </Field>
          <Btn variant="primary" onClick={() => void submit()}>
            Import text
          </Btn>
        </>
      )}
    </Panel>
  );
}

function SourceReader({ resourceId, onChanged }: { resourceId: number; onChanged: () => void }) {
  const toast = useToast();
  const text = useAsync<string>(() => api.getReadingText(resourceId), [resourceId]);
  const extracts = useAsync<ReadingExtract[]>(
    () => api.readingQueue(100).then((all) => all.filter((e) => e.resourceId === resourceId)),
    [resourceId],
  );
  const [quote, setQuote] = useState("");
  const [priority, setPriority] = useState(3);

  const addExtract = async () => {
    if (!quote.trim()) return;
    try {
      await api.createExtract({ resourceId, quote: quote.trim(), priority });
      setQuote("");
      void extracts.reload();
      onChanged();
      toast("Extract queued");
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel title="Reading source">
      {text.loading && <Spinner />}
      {text.data !== null && text.data !== undefined && (
        <div className="reading-text">
          {text.data.trim() === "" ? (
            <span className="muted">No imported text for this source.</span>
          ) : (
            text.data
          )}
        </div>
      )}

      <div className="muted" style={{ fontSize: 12, margin: "14px 0 6px" }}>
        EXTRACT A PASSAGE
      </div>
      <Field label="Passage" hint="paste or type the passage to extract">
        <textarea value={quote} onChange={(e) => setQuote(e.target.value)} rows={2} />
      </Field>
      <div className="row">
        <Field label="Priority">
          <select value={priority} onChange={(e) => setPriority(Number(e.target.value))} style={{ width: 120 }}>
            {[5, 4, 3, 2, 1].map((p) => (
              <option key={p} value={p}>
                {p} {p === 5 ? "(top)" : p === 1 ? "(low)" : ""}
              </option>
            ))}
          </select>
        </Field>
        <Btn variant="primary" onClick={() => void addExtract()} style={{ alignSelf: "flex-end", marginBottom: 12 }}>
          Add extract
        </Btn>
      </div>

      <div className="muted" style={{ fontSize: 12, margin: "8px 0 6px" }}>
        PENDING EXTRACTS · {extracts.data?.length ?? 0}
      </div>
      {extracts.data && extracts.data.length === 0 && (
        <Empty>No pending extracts. Convert them to cloze cards from the queue above.</Empty>
      )}
      <div className="list">
        {(extracts.data ?? []).map((e) => (
          <div key={e.id} className="list-item" style={{ cursor: "default", alignItems: "flex-start" }}>
            <Pill tone={e.priority >= 4 ? "active" : undefined}>P{e.priority}</Pill>
            <div className="grow">
              <div style={{ whiteSpace: "pre-wrap" }}>{e.quote}</div>
            </div>
          </div>
        ))}
      </div>
    </Panel>
  );
}

function ReadingQueue({
  extracts,
  decks,
  loading,
  onConverted,
}: {
  extracts: ReadingExtract[];
  decks: Deck[];
  loading: boolean;
  onConverted: () => void;
}) {
  return (
    <Panel title={`Reading queue · ${extracts.length} pending (highest priority first)`}>
      {loading && <Spinner />}
      {!loading && extracts.length === 0 && (
        <Empty>No pending extracts. Add some from a reading source below.</Empty>
      )}
      <div className="list">
        {extracts.map((e) => (
          <ExtractRow key={e.id} extract={e} decks={decks} onConverted={onConverted} />
        ))}
      </div>
    </Panel>
  );
}

function ExtractRow({
  extract,
  decks,
  onConverted,
}: {
  extract: ReadingExtract;
  decks: Deck[];
  onConverted: () => void;
}) {
  const toast = useToast();
  const [open, setOpen] = useState(false);
  const [cloze, setCloze] = useState(extract.quote);
  const [deckId, setDeckId] = useState<number | "">("");

  const convert = async () => {
    if (deckId === "") {
      toast("Pick a deck first", true);
      return;
    }
    if (!cloze.includes("{{")) {
      toast("Wrap the answer in {{double braces}} to make a cloze", true);
      return;
    }
    try {
      await api.extractToCloze(extract.id, Number(deckId), cloze);
      toast("Cloze card created");
      onConverted();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <div className="list-item" style={{ cursor: "default", alignItems: "flex-start" }}>
      <Pill tone={extract.priority >= 4 ? "active" : undefined}>P{extract.priority}</Pill>
      <div className="grow">
        <div style={{ whiteSpace: "pre-wrap" }}>{extract.quote}</div>
        <div className="muted" style={{ fontSize: 11 }}>{extract.resourceTitle}</div>
        {open && (
          <div style={{ marginTop: 8 }}>
            <Field label="Cloze text" hint="wrap the deletion in {{double braces}}">
              <textarea value={cloze} onChange={(e) => setCloze(e.target.value)} rows={2} />
            </Field>
            <div className="row">
              <select
                value={deckId}
                onChange={(e) => setDeckId(e.target.value === "" ? "" : Number(e.target.value))}
                style={{ width: 200 }}
              >
                <option value="">Deck…</option>
                {decks.map((d) => (
                  <option key={d.id} value={d.id}>{d.name}</option>
                ))}
              </select>
              <Btn variant="primary" onClick={() => void convert()}>
                Create cloze
              </Btn>
            </div>
          </div>
        )}
      </div>
      <Btn variant="ghost" onClick={() => setOpen(!open)}>
        {open ? "Close" : "→ Cloze"}
      </Btn>
    </div>
  );
}

// ---- Image-occlusion cards (PRD §6.3 [P2]) --------------------------------

function regionStyle(r: OcclusionRegion): CSSProperties {
  return {
    left: `${r.x * 100}%`,
    top: `${r.y * 100}%`,
    width: `${r.w * 100}%`,
    height: `${r.h * 100}%`,
  };
}

function Occlusion() {
  const toast = useToast();
  const decks = useAsync<Deck[]>(() => api.listDecks(), []);
  const cards = useAsync<OcclusionBrief[]>(() => api.listOcclusionCards(), []);

  const remove = async (cardId: number) => {
    if (!(await confirmAction("Delete this occlusion card and its image?"))) return;
    try {
      await api.deleteOcclusionCard(cardId);
      void cards.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <div className="tracklist-cols">
      <OcclusionCreator decks={decks.data ?? []} onCreated={() => void cards.reload()} />
      <Panel title={`Occlusion cards · ${cards.data?.length ?? 0}`}>
        {cards.loading && <Spinner />}
        {cards.data && cards.data.length === 0 && (
          <Empty>No occlusion cards yet. Attach an image and drag rectangles to mask.</Empty>
        )}
        <div className="list">
          {(cards.data ?? []).map((c) => (
            <div key={c.cardId} className="list-item" style={{ cursor: "default" }}>
              <div className="grow">
                <div className="title truncate">{c.label ?? `Occlusion #${c.cardId}`}</div>
                <div className="sub">
                  {c.deckName} · {c.regionCount} region{c.regionCount === 1 ? "" : "s"}
                </div>
              </div>
              <Btn variant="danger" onClick={() => void remove(c.cardId)}>
                ✕
              </Btn>
            </div>
          ))}
        </div>
      </Panel>
    </div>
  );
}

function OcclusionCreator({ decks, onCreated }: { decks: Deck[]; onCreated: () => void }) {
  const toast = useToast();
  const [sourcePath, setSourcePath] = useState<string | null>(null);
  const [dataUrl, setDataUrl] = useState<string | null>(null);
  const [regions, setRegions] = useState<OcclusionRegion[]>([]);
  const [draft, setDraft] = useState<OcclusionRegion | null>(null);
  const [deckId, setDeckId] = useState<number | "">("");
  const [label, setLabel] = useState("");
  const stageRef = useRef<HTMLDivElement | null>(null);
  const dragStart = useRef<{ x: number; y: number } | null>(null);

  const pick = async () => {
    try {
      const p = await openDialog({
        multiple: false,
        filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "gif", "webp", "bmp"] }],
      });
      if (typeof p === "string") {
        const url = await api.previewImage(p);
        setSourcePath(p);
        setDataUrl(url);
        setRegions([]);
      }
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const norm = (clientX: number, clientY: number) => {
    const el = stageRef.current;
    if (!el) return { x: 0, y: 0 };
    const rect = el.getBoundingClientRect();
    return {
      x: Math.min(1, Math.max(0, (clientX - rect.left) / rect.width)),
      y: Math.min(1, Math.max(0, (clientY - rect.top) / rect.height)),
    };
  };

  const onDown = (e: ReactMouseEvent) => {
    if (!dataUrl) return;
    const s = norm(e.clientX, e.clientY);
    dragStart.current = s;
    setDraft({ x: s.x, y: s.y, w: 0, h: 0, label: null });
  };
  const onMove = (e: ReactMouseEvent) => {
    if (!dragStart.current) return;
    const c = norm(e.clientX, e.clientY);
    const s = dragStart.current;
    setDraft({
      x: Math.min(s.x, c.x),
      y: Math.min(s.y, c.y),
      w: Math.abs(c.x - s.x),
      h: Math.abs(c.y - s.y),
      label: null,
    });
  };
  const onUp = () => {
    if (draft && draft.w > 0.015 && draft.h > 0.015) {
      setRegions((rs) => [...rs, draft]);
    }
    setDraft(null);
    dragStart.current = null;
  };

  const reset = () => {
    setSourcePath(null);
    setDataUrl(null);
    setRegions([]);
    setLabel("");
  };

  const submit = async () => {
    if (deckId === "") {
      toast("Pick a deck first", true);
      return;
    }
    if (!sourcePath || regions.length === 0) {
      toast("Choose an image and draw at least one region", true);
      return;
    }
    try {
      await api.createOcclusionCard({
        deckId: Number(deckId),
        sourcePath,
        regions,
        label: label.trim() || undefined,
      });
      toast("Occlusion card created");
      reset();
      onCreated();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel
      title="New occlusion card"
      action={
        <select
          value={deckId}
          onChange={(e) => setDeckId(e.target.value === "" ? "" : Number(e.target.value))}
          style={{ width: 200 }}
        >
          <option value="">Deck…</option>
          {decks.map((d) => (
            <option key={d.id} value={d.id}>
              {d.name}
            </option>
          ))}
        </select>
      }
    >
      <div className="row" style={{ marginBottom: 10 }}>
        <Btn variant="primary" onClick={() => void pick()}>
          {dataUrl ? "Change image…" : "Choose image…"}
        </Btn>
        <input
          type="text"
          placeholder="Label (optional, e.g. 'Cranial nerves')"
          value={label}
          onChange={(e) => setLabel(e.target.value)}
          style={{ flex: 1 }}
        />
      </div>

      {!dataUrl ? (
        <div className="muted" style={{ fontSize: 13 }}>
          Attach a diagram, map, or anatomy image, then drag rectangles over the parts to mask. The
          front hides them; the back reveals them — reviewed on the same FSRS schedule.
        </div>
      ) : (
        <>
          <div
            className="occl-wrap occl-edit"
            ref={stageRef}
            onMouseDown={onDown}
            onMouseMove={onMove}
            onMouseUp={onUp}
            onMouseLeave={onUp}
          >
            <img src={dataUrl} alt="occlusion source" className="occl-img" draggable={false} />
            {regions.map((r, i) => (
              <div key={i} className="occl-region masked" style={regionStyle(r)}>
                <button
                  className="occl-del"
                  onMouseDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    setRegions((rs) => rs.filter((_, j) => j !== i));
                  }}
                >
                  ✕
                </button>
              </div>
            ))}
            {draft && <div className="occl-region drafting" style={regionStyle(draft)} />}
          </div>
          <div className="row" style={{ marginTop: 10, justifyContent: "space-between" }}>
            <span className="muted" style={{ fontSize: 12 }}>
              {regions.length} region{regions.length === 1 ? "" : "s"} · drag to add, ✕ to remove
            </span>
            <Btn
              variant="primary"
              disabled={regions.length === 0 || deckId === ""}
              onClick={() => void submit()}
            >
              Create card
            </Btn>
          </div>
        </>
      )}
    </Panel>
  );
}

// ---- Themes → synthesis (PRD §6.5 [P3], §11(4) knowledge compounds) -------

function Themes() {
  const toast = useToast();
  const tags = useAsync<Tag[]>(() => api.listTags(), []);
  const [tagId, setTagId] = useState<number | null>(null);
  const ws = useAsync<ThemeWorkspace | null>(
    () => (tagId === null ? Promise.resolve(null) : api.themeWorkspace(tagId)),
    [tagId],
  );
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<{ entityType: string; entityId: number; title: string }[]>([]);

  useEffect(() => {
    if (tagId === null && query.trim() === "") {
      setHits([]);
      return;
    }
    let live = true;
    api
      .search(query, tagId)
      .then((h) => live && setHits(h))
      .catch(() => live && setHits([]));
    return () => {
      live = false;
    };
  }, [query, tagId]);

  const draft = async () => {
    if (tagId === null) return;
    try {
      const note = await api.draftSynthesisNote(tagId);
      toast(`Synthesis note "${note.title}" created — open it in Notes`);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const usedTags = (tags.data ?? []).filter((t) => t.usageCount > 0);

  return (
    <div className="tracklist-cols">
      <Panel title={`Tags · ${tags.data?.length ?? 0}`}>
        {tags.loading && <Spinner />}
        {tags.data && tags.data.length === 0 && (
          <Empty>No tags yet. Tag notes, highlights, and cards to build themes.</Empty>
        )}
        {tags.data && tags.data.length > 0 && usedTags.length === 0 && (
          <Empty>Tags exist but nothing is tagged yet.</Empty>
        )}
        <div className="row row-wrap">
          {usedTags.map((t) => (
            <button
              key={t.id}
              className={`chip ${tagId === t.id ? "chip-on" : ""}`}
              onClick={() => setTagId(t.id)}
            >
              #{t.name} · {t.usageCount}
            </button>
          ))}
        </div>
      </Panel>

      {tagId === null ? (
        <Panel>
          <Empty>Pick a tag to gather everything carrying it into a synthesis workspace.</Empty>
        </Panel>
      ) : (
        <Panel
          title={ws.data ? `Theme: #${ws.data.tag.name}` : "Theme"}
          action={
            <Btn variant="primary" onClick={() => void draft()}>
              Draft synthesis note
            </Btn>
          }
        >
          <Field label="Filter this theme (tag-scoped search)">
            <input
              type="search"
              placeholder="search within tagged items…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </Field>
          {query.trim() !== "" && (
            <div className="muted" style={{ fontSize: 12, marginBottom: 10 }}>
              {hits.length} match{hits.length === 1 ? "" : "es"}:{" "}
              {hits.slice(0, 8).map((h) => `${h.title} [${h.entityType}]`).join(" · ") || "—"}
            </div>
          )}

          {ws.loading && <Spinner />}
          {ws.data && (
            <>
              <ThemeSection label="NOTES" items={ws.data.notes.map((f) => f.title)} />
              <ThemeSection
                label="HIGHLIGHTS"
                items={ws.data.highlights.map((f) =>
                  f.source ? `${f.title} — ${f.source}` : f.title,
                )}
              />
              <ThemeSection
                label="CARDS"
                items={ws.data.cards.map((f) => (f.body ? `${f.title} — ${f.body}` : f.title))}
              />
              <ThemeSection label="RESOURCES" items={ws.data.resources.map((f) => f.title)} />
              <div className="muted" style={{ fontSize: 12, marginTop: 10 }}>
                "Draft synthesis note" seeds a permanent Note from these fragments — the loop that
                makes knowledge compound across domains.
              </div>
            </>
          )}
        </Panel>
      )}
    </div>
  );
}

function ThemeSection({ label, items }: { label: string; items: string[] }) {
  return (
    <div style={{ marginBottom: 14 }}>
      <div className="muted" style={{ fontSize: 12, marginBottom: 4 }}>
        {label} · {items.length}
      </div>
      {items.length === 0 ? (
        <div className="muted" style={{ fontSize: 13 }}>—</div>
      ) : (
        <div className="list">
          {items.slice(0, 30).map((s, i) => (
            <div key={i} className="theme-frag truncate">
              {s}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
