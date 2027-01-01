import { useState } from "react";
import type { ModuleNode, UnitNode } from "../../api/types";
import { Btn } from "../../components/ui";
import { Menu, type MenuItem } from "../../components/Menu";
import { bookAction, splitTitle, unitProgress } from "../../lib/curriculumView";

const STATUS_WORD: Record<string, string> = {
  planned: "Planned",
  active: "In progress",
  done: "Finished",
};

// How many chapters an open book shows before "Show all".
const CHAPTER_PREVIEW = 8;

export interface BookHandlers {
  onRead: (unit: UnitNode) => void;
  onSetStatus: (unitId: number, status: string) => void;
  onToggleChapter: (chapterId: number, done: boolean) => void;
}

interface BookRowProps extends BookHandlers {
  module: ModuleNode;
  node: UnitNode;
  /** Set when something above the row already offers this book's action. */
  hideAction?: boolean;
  /** Set when the Library still lists this book as one to get hold of. */
  toAcquire?: boolean;
}

/** One book: title and author, progress, at most one action, and its chapters
 *  on demand. Status changes live in the ⋯ menu so browsing cannot change them. */
export function BookRow({ module, node, hideAction, toAcquire, onRead, onSetStatus, onToggleChapter }: BookRowProps) {
  const u = node.unit;
  const { title, author } = splitTitle(u.name);
  const progress = unitProgress(node);
  const action = hideAction ? null : bookAction(module, node);
  const [open, setOpen] = useState(bookAction(module, node) === "Continue" && progress.hasChapters);
  const [showAll, setShowAll] = useState(false);

  const nextChapter = node.subunits.find((s) => s.status !== "done") ?? null;
  // Open on the next chapter: skip the ones already read unless asked for. The
  // starting point is fixed when the row mounts so ticking does not shift the list.
  const [previewStart] = useState(() =>
    Math.max(0, node.subunits.findIndex((s) => s.status !== "done") - 1),
  );
  const firstShown = showAll ? 0 : previewStart;
  const shown = showAll
    ? node.subunits
    : node.subunits.slice(firstShown, firstShown + CHAPTER_PREVIEW);
  const hidden = node.subunits.length - shown.length;

  // A book with chapters takes its status from them; only whole books are set by hand.
  const menu: MenuItem[] = progress.hasChapters
    ? []
    : ["planned", "active", "done"].map((status) => ({
        label: `Mark ${STATUS_WORD[status].toLowerCase()}`,
        current: u.status === status,
        onSelect: () => onSetStatus(u.id, status),
      }));

  const toggle = () => progress.hasChapters && setOpen(!open);

  return (
    <div className={`cv-book ${open ? "open" : ""}`}>
      {/* The whole row is a mouse target; the title button is the keyboard and
          screen-reader control, and its click reaches this handler by bubbling. */}
      <div className={`cv-book-row ${progress.hasChapters ? "expandable" : ""}`} onClick={toggle}>
        <span className={`cv-mark ${u.status}`} aria-hidden="true" />
        <div className="cv-book-text">
          {progress.hasChapters ? (
            <button type="button" className="cv-book-title cv-book-toggle" aria-expanded={open}>
              {title}
              <span className="cv-chev" aria-hidden="true">
                ▸
              </span>
            </button>
          ) : (
            <div className="cv-book-title">{title}</div>
          )}
          {(author || toAcquire) && (
            <div className="cv-book-author">
              {author}
              {toAcquire && <span className="cv-tag">To acquire</span>}
            </div>
          )}
        </div>
        <div className="cv-book-progress">
          {progress.hasChapters && (
            <>
              <span className="cv-progress" aria-hidden="true">
                <i style={{ width: `${progress.percent}%` }} />
              </span>
              <span className="cv-num">
                {progress.done} / {progress.total}
              </span>
            </>
          )}
        </div>
        {action ? (
          <Btn
            variant="primary"
            onClick={(e) => {
              e.stopPropagation();
              onRead(node);
            }}
          >
            {action}
          </Btn>
        ) : (
          <span className="cv-quiet">{STATUS_WORD[u.status] ?? u.status}</span>
        )}
        <Menu label={`More actions for ${title}`} items={menu} />
      </div>

      {open && progress.hasChapters && (
        <div className="cv-chapters">
          {firstShown > 0 && (
            <button type="button" className="cv-rest" onClick={() => setShowAll(true)}>
              {firstShown} earlier, already read
            </button>
          )}
          {shown.map((s) => {
            const done = s.status === "done";
            return (
              <label key={s.id} className={`cv-chapter ${done ? "done" : ""} ${s === nextChapter ? "next" : ""}`}>
                <input
                  type="checkbox"
                  checked={done}
                  onChange={(e) => onToggleChapter(s.id, e.target.checked)}
                />
                <span className="cv-chapter-name">{s.name}</span>
                {s === nextChapter && <span className="cv-tag">Next</span>}
              </label>
            );
          })}
          {!showAll && hidden - firstShown > 0 && (
            <button type="button" className="cv-rest" onClick={() => setShowAll(true)}>
              Show all {node.subunits.length} chapters
            </button>
          )}
        </div>
      )}
    </div>
  );
}
