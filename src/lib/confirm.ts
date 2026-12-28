import { confirm } from "@tauri-apps/plugin-dialog";

/**
 * Ask the user to confirm a destructive or hard-to-undo action with a native
 * dialog. Always `await` it: Tauri replaces `window.confirm` with an async
 * function, so the browser idiom `if (!window.confirm(...)) return;` never
 * blocks. Fails closed — if the dialog can't be shown, the action is declined.
 */
export async function confirmAction(message: string): Promise<boolean> {
  try {
    return (await confirm(message, { title: "Mentat", kind: "warning" })) === true;
  } catch {
    return false;
  }
}
