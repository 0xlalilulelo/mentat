// Training cycles were retired when Mentat became learning-only. The Settings
// panel survives solely so a vault that already holds a cycle can export or
// delete it; with no cycles there is nothing to show and no way to add one.
export function showCyclePanel(cycles: readonly unknown[] | null): boolean {
  return cycles !== null && cycles.length > 0;
}
