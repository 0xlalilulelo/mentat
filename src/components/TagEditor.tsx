// Inline tag editor — attach/detach tags on any entity (PRD §5.1 cross-cutting).
// Reused across notes, resources, highlights, and cards. Self-contained: loads
// the entity's tags, and an `<input>` with a datalist of existing tag names adds
// either an existing tag or a brand-new one (the backend find-or-creates).
import { useEffect, useState } from "react";
import * as api from "../api";
import type { Tag } from "../api/types";
import { getErrorMessage } from "../lib/useAsync";
import { useToast } from "./toast";

interface TagEditorProps {
  entityType: string;
  entityId: number;
  /** Bump to force a reload (e.g. when the selected entity changes). */
  reloadKey?: number | string;
  /** All known tag names, for autocomplete. */
  suggestions?: string[];
  onChanged?: () => void;
}

export function TagEditor({
  entityType,
  entityId,
  reloadKey,
  suggestions = [],
  onChanged,
}: TagEditorProps) {
  const toast = useToast();
  const [tags, setTags] = useState<Tag[]>([]);
  const [draft, setDraft] = useState("");

  useEffect(() => {
    let live = true;
    api
      .tagsForEntity(entityType, entityId)
      .then((t) => live && setTags(t))
      .catch(() => live && setTags([]));
    return () => {
      live = false;
    };
  }, [entityType, entityId, reloadKey]);

  const add = async () => {
    const name = draft.trim();
    if (!name) return;
    try {
      await api.attachTag({ name, entityType, entityId });
      setDraft("");
      setTags(await api.tagsForEntity(entityType, entityId));
      onChanged?.();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const remove = async (tagId: number) => {
    try {
      await api.detachTag(tagId, entityType, entityId);
      setTags((prev) => prev.filter((t) => t.id !== tagId));
      onChanged?.();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const listId = `tags-${entityType}`;
  return (
    <div className="tag-editor">
      {tags.map((t) => (
        <span key={t.id} className="tag-chip">
          #{t.name}
          <button className="tag-x" title="Remove tag" onClick={() => void remove(t.id)}>
            ×
          </button>
        </span>
      ))}
      <input
        className="tag-input"
        list={listId}
        placeholder="+ tag"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            void add();
          }
        }}
        onBlur={() => draft.trim() && void add()}
      />
      <datalist id={listId}>
        {suggestions.map((s) => (
          <option key={s} value={s} />
        ))}
      </datalist>
    </div>
  );
}
