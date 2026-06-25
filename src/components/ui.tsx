import type { ButtonHTMLAttributes, ReactNode } from "react";

interface PanelProps {
  title?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}

export function Panel({ title, action, children, className }: PanelProps) {
  return (
    <section className={`panel ${className ?? ""}`}>
      {(title || action) && (
        <header className="panel-head">
          <h2>{title}</h2>
          {action}
        </header>
      )}
      <div className="panel-body">{children}</div>
    </section>
  );
}

interface StatProps {
  value: ReactNode;
  label: string;
  hint?: ReactNode;
  accent?: boolean;
}

export function Stat({ value, label, hint, accent }: StatProps) {
  return (
    <div className={`stat ${accent ? "stat-accent" : ""}`}>
      <div className="stat-value">{value}</div>
      <div className="stat-label">{label}</div>
      {hint != null && <div className="stat-hint">{hint}</div>}
    </div>
  );
}

type Variant = "primary" | "ghost" | "danger" | "subtle";

interface BtnProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
}

export function Btn({ variant = "subtle", className, ...rest }: BtnProps) {
  return <button className={`btn btn-${variant} ${className ?? ""}`} {...rest} />;
}

export function Spinner({ label }: { label?: string }) {
  return (
    <div className="spinner">
      <span className="spinner-dot" />
      {label ?? "Loading…"}
    </div>
  );
}

export function ErrorBanner({ message, onRetry }: { message: string; onRetry?: () => void }) {
  return (
    <div className="error-banner">
      <span>⚠ {message}</span>
      {onRetry && (
        <Btn variant="ghost" onClick={onRetry}>
          Retry
        </Btn>
      )}
    </div>
  );
}

export function Empty({ children }: { children: ReactNode }) {
  return <div className="empty">{children}</div>;
}

export function Pill({ children, tone }: { children: ReactNode; tone?: string }) {
  return <span className={`pill ${tone ? `pill-${tone}` : ""}`}>{children}</span>;
}

interface FieldProps {
  label: string;
  children: ReactNode;
  hint?: ReactNode;
}

export function Field({ label, children, hint }: FieldProps) {
  return (
    <label className="field">
      <span className="field-label">{label}</span>
      {children}
      {hint != null && <span className="field-hint">{hint}</span>}
    </label>
  );
}
