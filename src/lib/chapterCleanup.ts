import type { SubunitPruneReport } from "../api/types";

// Wording for the Settings "Clean up chapters" action: the prompt shown before
// leftover chapter entries are removed, and the toast shown afterwards.

function count(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

const books = (n: number): string => count(n, "book", "books");

export function hasCleanup(report: SubunitPruneReport): boolean {
  return report.removed > 0 || report.renamed > 0;
}

export function cleanupPrompt(report: SubunitPruneReport): string {
  const parts: string[] = [];
  if (report.removed > 0) {
    parts.push(
      `Remove ${count(report.removed, "leftover entry", "leftover entries")} (covers, indexes, scan labels) from the chapter lists of ${books(report.unitsChanged)}?`,
    );
  }
  if (report.removedDone > 0) {
    parts.push(
      `${report.removedDone} of the removed entries ${report.removedDone === 1 ? "is" : "are"} ticked as done; real chapters keep their ticks.`,
    );
  }
  if (report.renamed > 0) {
    const titles = count(report.renamed, "damaged title", "damaged titles");
    parts.push(
      report.removed > 0
        ? `${titles} will be repaired.`
        : `Repair ${titles} in the chapter lists of ${books(report.unitsChanged)}?`,
    );
  }
  if (report.unitsCompleted > 0) {
    parts.push(
      `${books(report.unitsCompleted)} will be marked finished, because only leftovers were still open.`,
    );
  }
  parts.push("A backup is taken first.");
  return parts.join(" ");
}

export function cleanupResult(report: SubunitPruneReport): string {
  const done: string[] = [];
  if (report.removed > 0) {
    done.push(`removed ${count(report.removed, "leftover entry", "leftover entries")}`);
  }
  if (report.renamed > 0) {
    done.push(`repaired ${count(report.renamed, "title", "titles")}`);
  }
  const text = `${done.join(" and ")} across ${books(report.unitsChanged)}`;
  return text.charAt(0).toUpperCase() + text.slice(1);
}
