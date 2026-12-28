import { getVersion } from "@tauri-apps/api/app";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ATTRIBUTION_GROUPS, type Attribution } from "../lib/about";
import { getErrorMessage, useAsync } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Btn, Panel, Pill } from "../components/ui";

interface AttributionRowProps {
  item: Attribution;
  onOpen: (url: string) => void;
}

function AttributionRow({ item, onOpen }: AttributionRowProps) {
  return (
    <div className="list-item" style={{ alignItems: "flex-start" }}>
      <div className="grow">
        <div className="title">{item.name}</div>
        {item.notice && <div className="sub">{item.notice}</div>}
        <button
          type="button"
          className="link mono dim"
          style={{ fontSize: 11, padding: 0, background: "none", border: 0, cursor: "pointer" }}
          onClick={() => onOpen(item.url)}
        >
          {item.url.replace(/^https:\/\//, "")}
        </button>
      </div>
      <Pill>{item.licence}</Pill>
    </div>
  );
}

// Settings → About: which build this is, and the credits its licences require
// (the Greek packs are CC BY-SA, the fonts OFL — both ask to be named).
interface AboutProps {
  /** Reopen the first-run welcome page. */
  onShowWelcome: () => void;
}

export function About({ onShowWelcome }: AboutProps) {
  const toast = useToast();
  const version = useAsync(getVersion, []);

  const open = (url: string) => {
    openUrl(url).catch((e: unknown) => toast(getErrorMessage(e), true));
  };

  return (
    <Panel
      title="About Mentat"
      action={
        <Btn variant="ghost" onClick={onShowWelcome}>
          Show the welcome page
        </Btn>
      }
    >
      <p style={{ marginTop: 0 }}>
        Version <span className="mono">{version.data ?? "…"}</span>
        <span className="dim"> · your data stays on this computer, in your vault folder.</span>
      </p>
      <p className="dim">Mentat is built from, and includes, the work of others:</p>
      {ATTRIBUTION_GROUPS.map((group) => (
        <div key={group.title} style={{ marginTop: 16 }}>
          <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>
            {group.title}
          </div>
          {group.note && (
            <p className="dim" style={{ marginTop: 0, fontSize: 13 }}>
              {group.note}
            </p>
          )}
          <div className="list">
            {group.items.map((item) => (
              <AttributionRow key={item.name} item={item} onOpen={open} />
            ))}
          </div>
        </div>
      ))}
    </Panel>
  );
}
