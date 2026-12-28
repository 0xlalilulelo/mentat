// The app's screens and the sidebar that offers them.

export type View =
  | "today"
  | "review"
  | "curriculum"
  | "library"
  | "palaces"
  | "train"
  | "progress"
  | "settings";

export interface NavDef {
  id: View;
  label: string;
  icon: string;
}

// "train" is a View but deliberately absent here: the session logger is not
// ready to show people, so it is reachable only from a generated session on
// Today, never from the sidebar.
export const NAV: readonly NavDef[] = [
  { id: "today", label: "Today", icon: "◎" },
  { id: "review", label: "Review", icon: "↻" },
  { id: "curriculum", label: "Curriculum", icon: "❏" },
  { id: "library", label: "Library", icon: "▤" },
  { id: "palaces", label: "Palaces", icon: "◇" },
  { id: "progress", label: "Progress", icon: "▦" },
  { id: "settings", label: "Settings", icon: "⚙" },
];
