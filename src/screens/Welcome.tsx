import type { View } from "../lib/nav";
import { WELCOME_STEPS } from "../lib/onboarding";
import { Btn, Panel } from "../components/ui";

interface WelcomeProps {
  /** Where the vault lives, shown so the user knows where their data is. */
  vaultPath: string;
  /** Close the page, optionally landing on a particular screen. */
  onDone: (goTo?: View) => void;
}

// One page, shown once on a new vault (see lib/onboarding.ts).
export default function Welcome({ vaultPath, onDone }: WelcomeProps) {
  return (
    <>
      <div className="content-head">
        <div>
          <h1>Welcome to Mentat</h1>
          <div className="subtitle">
            A reading plan, a reader and a review deck in one place. Four things to know.
          </div>
        </div>
      </div>

      <Panel>
        <div className="list">
          {WELCOME_STEPS.map((step, i) => (
            <div key={step.title} className="list-item" style={{ alignItems: "flex-start", gap: 14 }}>
              <div className="mono dim" style={{ fontSize: 17, minWidth: 22 }}>
                {i + 1}
              </div>
              <div className="grow">
                <div className="title">{step.title}</div>
                <div className="sub" style={{ whiteSpace: "normal" }}>
                  {step.body}
                </div>
              </div>
              {step.goTo && step.action && (
                <Btn variant={i === 0 ? "primary" : "ghost"} onClick={() => onDone(step.goTo)}>
                  {step.action}
                </Btn>
              )}
            </div>
          ))}
        </div>
      </Panel>

      <Panel title="Your data">
        <p style={{ marginTop: 0 }}>
          Everything you do is saved on this computer, in your vault folder. Nothing is sent
          anywhere. Mentat takes a backup each time you close it.
        </p>
        {vaultPath && <div className="mono dim truncate">{vaultPath}</div>}
        <div className="row" style={{ marginTop: 14 }}>
          <Btn variant="subtle" onClick={() => onDone()}>
            Skip for now
          </Btn>
          <span className="muted" style={{ fontSize: 12 }}>
            You can reopen this page from Settings → About.
          </span>
        </div>
      </Panel>
    </>
  );
}
