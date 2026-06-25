import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "../api";
import type { CurriculumStats, Settings as SettingsT, SnapshotInfo, VaultInfo } from "../api/types";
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
        <Panel title="Curriculum loaded as data">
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

function Scheduling({ current, onSaved }: { current: SettingsT; onSaved: () => void }) {
  const toast = useToast();
  const [retention, setRetention] = useState(String(current.requestRetention));
  const [newPerDay, setNewPerDay] = useState(String(current.newCardsPerDay));
  const [timebox, setTimebox] = useState(String(current.reviewTimeboxMin));
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setRetention(String(current.requestRetention));
    setNewPerDay(String(current.newCardsPerDay));
    setTimebox(String(current.reviewTimeboxMin));
  }, [current]);

  const save = async () => {
    setBusy(true);
    try {
      await api.updateSettings({
        requestRetention: Number(retention),
        newCardsPerDay: Number(newPerDay),
        reviewTimeboxMin: Number(timebox),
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
    </Panel>
  );
}
