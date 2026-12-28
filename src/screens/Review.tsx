import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as api from "../api";
import type { ReviewFocus } from "../App";
import type { AnswerSpec, GradePreview, OcclusionCard, ReviewCard, ReviewQueue } from "../api/types";
import { parseAnswerSpec, RATING_LABEL } from "../api/types";
import { useToast } from "../components/toast";
import { getErrorMessage } from "../lib/useAsync";
import { createGate } from "../lib/gate";
import { Btn, Panel, Spinner } from "../components/ui";

// An image-occlusion card (PRD §6.3 [P2]): the source image with rectangles
// masked on the front and revealed (outlined + labelled) on the back.
function OcclusionView({ data, revealed }: { data: OcclusionCard; revealed: boolean }) {
  return (
    <div className="occl-wrap">
      <img src={data.imageDataUrl} alt={data.label ?? "occlusion"} className="occl-img" />
      {data.regions.map((r, i) => (
        <div
          key={i}
          className={`occl-region ${revealed ? "revealed" : "masked"}`}
          style={{
            left: `${r.x * 100}%`,
            top: `${r.y * 100}%`,
            width: `${r.w * 100}%`,
            height: `${r.h * 100}%`,
          }}
        >
          {revealed && r.label ? <span className="occl-label">{r.label}</span> : null}
        </div>
      ))}
    </div>
  );
}

function fmtInterval(days: number): string {
  if (days <= 0) return "<1d";
  if (days < 30) return `${days}d`;
  if (days < 365) return `${Math.round(days / 30)}mo`;
  return `${(days / 365).toFixed(days < 730 ? 1 : 0)}y`;
}

// Cloze deletions are marked with {{double braces}} (see incremental reading).
const CLOZE = /\{\{(.+?)\}\}/g;
const clozeReveal = (text: string) => text.replace(CLOZE, "$1");

interface ClozeSeg {
  text: string;
  blank: number; // 1-based blank ordinal; 0 = plain text between blanks
}

function clozeSegments(text: string): ClozeSeg[] {
  const segs: ClozeSeg[] = [];
  let last = 0;
  let n = 0;
  for (const m of text.matchAll(CLOZE)) {
    if (m.index > last) segs.push({ text: text.slice(last, m.index), blank: 0 });
    segs.push({ text: m[1], blank: ++n });
    last = m.index + m[0].length;
  }
  if (last < text.length) segs.push({ text: text.slice(last), blank: 0 });
  return segs;
}

// Typed-answer comparison (v1.7 CR-4). "strip-diacritics" (the default) also
// casefolds and levels final sigma, so a plain-keyboard λογος matches λόγος;
// "casefold" keeps diacritics but ignores case; "exact" is strict.
type NormalizeMode = "exact" | "casefold" | "strip-diacritics";

function normalizeTyped(s: string, mode: NormalizeMode): string {
  let t = s.trim();
  // Even "exact" must compare canonically — different keyboards compose
  // polytonic Greek as NFC or NFD for visually identical text.
  if (mode === "exact") return t.normalize("NFC");
  t = t.toLowerCase().replace(/ς/g, "σ"); // final sigma → sigma
  if (mode !== "casefold") {
    t = t.normalize("NFD").replace(/[̀-ͯ]/g, ""); // all polytonic marks decompose into this block
  }
  return t.normalize("NFC");
}

function typedMatches(input: string, spec: Extract<AnswerSpec, { kind: "typed" }>): boolean {
  const mode = spec.normalize ?? "strip-diacritics";
  const given = normalizeTyped(input, mode);
  return given.length > 0 && spec.accept.some((a) => normalizeTyped(a, mode) === given);
}

// Per-blank cloze (v1.7 CR-2): with a clozeIndex, only that blank is occluded —
// sibling blanks are context and render as plain text. index null = legacy
// occlude-all. On reveal, the card's own blank(s) fill in place, emphasized.
function ClozeText({
  text,
  index,
  revealed,
}: {
  text: string;
  index: number | null;
  revealed: boolean;
}) {
  return (
    <>
      {clozeSegments(text).map((s, i) => {
        const isTarget = s.blank > 0 && (index === null || s.blank === index);
        if (!isTarget) return <span key={i}>{s.text}</span>;
        return (
          <span key={i} className={`cloze-gap ${revealed ? "revealed" : ""}`}>
            {revealed ? s.text : "[…]"}
          </span>
        );
      })}
    </>
  );
}

// `focus` (Impl. Update v1.5, CR-7) scopes the whole session to one deck — the
// one-tap entry from Today's vocab step. Unfocused behavior is unchanged.
export default function Review({ focus, onDone }: { focus?: ReviewFocus; onDone: () => void }) {
  const toast = useToast();
  const [card, setCard] = useState<ReviewCard | null>(null);
  const [occl, setOccl] = useState<OcclusionCard | null>(null);
  const [previews, setPreviews] = useState<GradePreview[]>([]);
  const [queue, setQueue] = useState<ReviewQueue | null>(null);
  const [revealed, setRevealed] = useState(false);
  const [loading, setLoading] = useState(true);
  const [done, setDone] = useState(false);
  const [completed, setCompleted] = useState(0);
  const [leeches, setLeeches] = useState(0);
  // Structured answers (v1.7 CR-4): picker selections / typed input, and the
  // verdict once submitted (null = not yet answered).
  const [picks, setPicks] = useState<Record<number, string>>({});
  const [typed, setTyped] = useState("");
  const [answeredCorrect, setAnsweredCorrect] = useState<boolean | null>(null);
  const [gaveUp, setGaveUp] = useState(false);
  // Mnemonic (v1.7 CR-9): draft !== null means the inline editor is open;
  // `mnemonicShown` reveals an existing hook on demand for healthy cards.
  const [mnemonicDraft, setMnemonicDraft] = useState<string | null>(null);
  const [mnemonicShown, setMnemonicShown] = useState(false);
  const shownAt = useRef<number>(Date.now());
  // Interleaving (PRD §6.3 [P3]): when on, ask for a card from a *different* deck
  // than the last, so the session mixes skills. Off → strict soonest-due.
  const [loadFailed, setLoadFailed] = useState(false);
  const interleave = useRef(false);
  const lastDeckId = useRef<number | null>(null);

  const loadNext = useCallback(async () => {
    setLoading(true);
    setLoadFailed(false);
    try {
      const deckId = focus?.deckId ?? null;
      // Interleaving mixes decks — meaningless inside a single-deck session.
      const exclude = !deckId && interleave.current ? lastDeckId.current : null;
      const [q, c] = await Promise.all([
        api.reviewQueue(deckId),
        api.nextReviewCard(exclude, deckId),
      ]);
      setQueue(q);
      if (!c) {
        setCard(null);
        setDone(true);
      } else {
        setCard(c);
        setRevealed(false);
        setOccl(null);
        setPicks({});
        setTyped("");
        setAnsweredCorrect(null);
        setGaveUp(false);
        setMnemonicDraft(null);
        setMnemonicShown(false);
        shownAt.current = Date.now();
        if (c.cardType === "occlusion") {
          // Image + regions are loaded lazily so the review queue stays light.
          api.cardOcclusion(c.id).then(setOccl).catch(() => setOccl(null));
        }
        try {
          setPreviews(await api.previewCard(c.id));
        } catch {
          setPreviews([]);
        }
      }
    } catch (e) {
      setLoadFailed(true);
      toast(getErrorMessage(e), true);
    } finally {
      setLoading(false);
    }
  }, [toast, focus]);

  useEffect(() => {
    // Resolve the interleave preference *before* the first card loads, so the
    // first card honours interleaving too (loadNext reads interleave.current).
    api
      .getSettings()
      .then((s) => {
        interleave.current = s.interleaveReviews;
      })
      .catch(() => {})
      .finally(() => void loadNext());
  }, [loadNext]);

  // One grade at a time: the gate stays shut from the keypress until the next
  // card has loaded, so a key-repeat or double click can't grade a card twice
  // (which would write two review-log rows and skew its schedule).
  const gradeGate = useRef(createGate());
  const grade = useCallback(
    (rating: number) => {
      if (!card) return;
      void gradeGate.current.run(async () => {
        const dur = Date.now() - shownAt.current;
        try {
          const outcome = await api.gradeCard(card.id, rating, dur);
          if (outcome.leech) {
            setLeeches((n) => n + 1);
            toast("Card parked as a leech — rewrite it under Settings → Leeches.");
          }
          lastDeckId.current = card.deckId;
          setCompleted((n) => n + 1);
          // The grade is recorded: take the card off screen before loading the
          // next, so a failed load can never leave it up to be graded again.
          setCard(null);
          await loadNext();
        } catch (e) {
          toast(getErrorMessage(e), true);
        }
      });
    },
    [card, loadNext, toast],
  );

  // Structured-answer plumbing (v1.7 CR-4). The spec lives in pack data; a
  // card with one cannot be flipped unanswered — retrieval is forced, and the
  // verdict pre-selects the grade (correct → Good, wrong → Again), overridable.
  const spec = useMemo(() => (card ? parseAnswerSpec(card.answerJson) : null), [card]);
  const recommended: number | null = spec
    ? answeredCorrect === null
      ? null
      : answeredCorrect
        ? 3
        : 1
    : 3;

  const submitChoices = useCallback(() => {
    if (!spec || spec.kind !== "choices") return;
    if (spec.dimensions.some((_, i) => !picks[i])) return;
    setAnsweredCorrect(spec.dimensions.every((_, i) => picks[i] === spec.correct[i]));
    setRevealed(true);
  }, [spec, picks]);

  const submitTyped = useCallback(() => {
    if (!spec || spec.kind !== "typed") return;
    setAnsweredCorrect(typedMatches(typed, spec));
    setRevealed(true);
  }, [spec, typed]);

  // The escape hatch: seeing the answer without attempting counts as a miss.
  const giveUp = useCallback(() => {
    if (!spec) return;
    setAnsweredCorrect(false);
    setGaveUp(true);
    setRevealed(true);
  }, [spec]);

  // Hook order: declared before the early returns below — a conditional hook
  // crashes React the moment the loading spinner gives way to the first card.
  const saveMnemonic = useCallback(async () => {
    if (!card || mnemonicDraft === null) return;
    const value = mnemonicDraft.trim() || null;
    try {
      await api.setCardMnemonic(card.id, value);
      setCard({ ...card, mnemonic: value });
      setMnemonicDraft(null);
      setMnemonicShown(true);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  }, [card, mnemonicDraft, toast]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (done) return;
      // A held key must not reveal-and-grade its way through the queue.
      if (e.repeat) return;
      const inInput = e.target instanceof HTMLInputElement;
      if (!revealed) {
        if (spec) {
          // No flip-and-nod: only a submitted answer (or the explicit
          // show-answer button) reveals a structured card.
          if (e.code === "Enter" && !inInput && spec.kind === "choices") {
            e.preventDefault();
            submitChoices();
          }
          return;
        }
        if (e.code === "Space" || e.code === "Enter") {
          e.preventDefault();
          setRevealed(true);
        }
        return;
      }
      if (inInput) return;
      if (["1", "2", "3", "4"].includes(e.key)) {
        e.preventDefault();
        void grade(Number(e.key));
        return;
      }
      // Enter/Space accepts the recommended grade on a structured card.
      if (spec && recommended !== null && (e.code === "Enter" || e.code === "Space")) {
        e.preventDefault();
        void grade(recommended);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [revealed, done, grade, spec, submitChoices, recommended]);

  const remaining = queue ? queue.dueCount + queue.newCount : 0;
  const total = completed + remaining;
  const pct = total > 0 ? Math.round((completed / total) * 100) : 100;

  if (loading && !card && !done) return <Spinner label="Loading review…" />;

  if (done) {
    return (
      <div className="review-stage">
        <div className="content-head">
          <h1>Review complete</h1>
        </div>
        <Panel>
          <div className="col" style={{ alignItems: "center", textAlign: "center", gap: 14 }}>
            <div style={{ fontSize: 44 }}>✓</div>
            <div style={{ fontSize: 18, fontWeight: 600 }}>
              {completed} card{completed === 1 ? "" : "s"} reviewed
            </div>
            <div className="muted">
              {focus
                ? `${focus.label} is clear for now. Come back as cards mature.`
                : "The due queue is clear. Come back later as cards mature."}
            </div>
            {leeches > 0 && (
              <div className="muted">
                {leeches} card{leeches === 1 ? "" : "s"} parked as leech
                {leeches === 1 ? "" : "es"} this session — rewrite them under Settings → Leeches.
              </div>
            )}
            <Btn variant="primary" onClick={onDone}>
              Back to Today
            </Btn>
          </div>
        </Panel>
      </div>
    );
  }

  if (!card) {
    if (!loadFailed) return <Spinner label="Loading review…" />;
    return (
      <Panel title="Couldn't load the next card">
        <div className="col">
          <div className="muted">Your last grade was saved. Try again to continue.</div>
          <div className="row">
            <Btn variant="primary" onClick={() => void loadNext()}>
              Retry
            </Btn>
            <Btn variant="ghost" onClick={onDone}>
              Back to Today
            </Btn>
          </div>
        </div>
      </Panel>
    );
  }

  const isOcclusion = card.cardType === "occlusion";
  const isCloze = card.cardType === "cloze" && !!card.clozeText;
  const front = card.front ?? (card.clozeText ? clozeReveal(card.clozeText) : "(no front)");
  const back = card.back ?? "";

  const previewFor = (rating: number) => previews.find((p) => p.rating === rating);

  // The memory hook surfaces itself when the card is struggling (learning /
  // relearning, or a structured answer just missed); otherwise it stays behind
  // a quiet toggle so healthy recalls aren't primed by it.
  const struggling = card
    ? card.state === 1 || card.state === 3 || answeredCorrect === false
    : false;
  const mnemonicRow = card && revealed && (
    <div className="mnemonic-row" onClick={(e) => e.stopPropagation()}>
      {mnemonicDraft !== null ? (
        <>
          <input
            className="mnemonic-input"
            autoFocus
            value={mnemonicDraft}
            placeholder="A hook that links form to meaning…"
            onChange={(e) => setMnemonicDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void saveMnemonic();
              }
              if (e.key === "Escape") setMnemonicDraft(null);
            }}
          />
          <button className="mnemonic-link" onClick={() => void saveMnemonic()}>
            save
          </button>
          <button className="mnemonic-link" onClick={() => setMnemonicDraft(null)}>
            cancel
          </button>
        </>
      ) : card.mnemonic ? (
        struggling || mnemonicShown ? (
          <>
            <span className="mnemonic-text">{card.mnemonic}</span>
            <button className="mnemonic-link" onClick={() => setMnemonicDraft(card.mnemonic ?? "")}>
              edit
            </button>
          </>
        ) : (
          <button className="mnemonic-link" onClick={() => setMnemonicShown(true)}>
            show mnemonic
          </button>
        )
      ) : (
        <button className="mnemonic-link" onClick={() => setMnemonicDraft("")}>
          + mnemonic
        </button>
      )}
    </div>
  );

  // The structured-answer surface (pickers or typed input), shown in place of
  // "press Space to reveal"; after submit it re-renders as the marked result.
  const answerSurface = spec && (
    <div className="answer-surface" onClick={(e) => e.stopPropagation()}>
      {spec.kind === "choices" ? (
        <>
          {spec.dimensions.map((d, i) => (
            <div key={d.name} className="answer-dim">
              <span className="dim-name">{d.name}</span>
              {d.options.map((o) => {
                const picked = picks[i] === o;
                const cls = revealed
                  ? o === spec.correct[i]
                    ? "right"
                    : picked
                      ? "wrong"
                      : ""
                  : picked
                    ? "picked"
                    : "";
                return (
                  <button
                    key={o}
                    className={`opt-btn ${cls}`}
                    disabled={revealed}
                    onClick={() => setPicks((p) => ({ ...p, [i]: o }))}
                  >
                    {o}
                  </button>
                );
              })}
            </div>
          ))}
          {!revealed && (
            <div className="row" style={{ gap: 8 }}>
              <Btn
                variant="primary"
                disabled={spec.dimensions.some((_, i) => !picks[i])}
                onClick={submitChoices}
              >
                Check
              </Btn>
              <Btn onClick={giveUp}>Show answer</Btn>
            </div>
          )}
        </>
      ) : !revealed ? (
        <>
          <input
            className="typed-answer"
            autoFocus
            value={typed}
            placeholder="Type the answer…"
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                submitTyped();
              }
            }}
          />
          <div className="row" style={{ gap: 8 }}>
            <Btn variant="primary" onClick={submitTyped}>
              Check
            </Btn>
            <Btn onClick={giveUp}>Show answer</Btn>
          </div>
        </>
      ) : (
        <div className={`typed-verdict ${answeredCorrect ? "right" : "wrong"}`}>
          {gaveUp
            ? "Shown without answering — counts as a miss"
            : `“${typed.trim() || "—"}” — ${answeredCorrect ? "correct" : "not accepted"}`}
        </div>
      )}
    </div>
  );

  return (
    <div className="review-stage">
      <div className="content-head">
        <div>
          <h1>Review</h1>
          <div className="subtitle">
            {card.deckName} · {remaining} left
            {focus && <> · this deck only</>}
          </div>
        </div>
      </div>

      <div className="progressbar">
        <span style={{ width: `${pct}%` }} />
      </div>

      <div className="flashcard" onClick={() => !revealed && !spec && setRevealed(true)}>
        {isOcclusion ? (
          <>
            {card.front && <div className="front" style={{ fontSize: 16 }}>{card.front}</div>}
            {occl ? (
              <OcclusionView data={occl} revealed={revealed} />
            ) : (
              <Spinner label="Loading image…" />
            )}
            {!revealed && (
              <div className="muted" style={{ fontSize: 13, marginTop: 8 }}>
                Recall the masked region{occl && occl.regions.length === 1 ? "" : "s"} · Space to reveal
              </div>
            )}
          </>
        ) : isCloze ? (
          <>
            <div className="front">
              <ClozeText
                text={card.clozeText as string}
                index={card.clozeIndex}
                revealed={revealed}
              />
            </div>
            {revealed && back && (
              <>
                <div className="divider" />
                <div className="back">{back}</div>
              </>
            )}
            {answerSurface}
            {!revealed && !spec && (
              <div className="muted" style={{ fontSize: 13 }}>
                Recall the missing {card.clozeIndex !== null ? "cell" : "cells"} · Space to reveal
              </div>
            )}
          </>
        ) : (
          <>
            <div className="front">{front}</div>
            {revealed && (
              <>
                <div className="divider" />
                <div className="back">{back}</div>
              </>
            )}
            {answerSurface}
            {!revealed && !spec && (
              <div className="muted" style={{ fontSize: 13 }}>
                Press Space to reveal
              </div>
            )}
          </>
        )}
        {mnemonicRow}
      </div>

      {revealed && (
        <div className="grade-row">
          {[1, 2, 3, 4].map((r) => {
            const p = previewFor(r);
            // The filled plate marks the recommendation: Good by default, or
            // whatever the structured answer earned (wrong → Again in red).
            const isRec = r === (recommended ?? 3);
            return (
              <button
                key={r}
                className={`grade-btn ${r === 1 ? "grade-again" : ""} ${
                  isRec ? (r === 1 ? "grade-rec" : "grade-good") : ""
                }`}
                onClick={() => void grade(r)}
              >
                <span className="g-label">{RATING_LABEL[r]}</span>
                <span className="g-int">{p ? fmtInterval(p.intervalDays) : "—"}</span>
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
