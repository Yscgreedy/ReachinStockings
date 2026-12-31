import type { KeyEvent } from "nsh";
import type { StudioBridge } from "reachin/studio";

export type ShortcutBridge = Pick<
  StudioBridge,
  "resetCamera" | "setStyleProfile" | "toggleWireframe" | "cyclePosePreset" | "toggleWalk"
>;

/**
 * Mirrors legacy `apps/reachin-studio/src/ui.rs` keyboard shortcuts:
 * `R` reset camera, `1/2/3` style profile, `W` wireframe, `P` cycle pose, `Space` walk.
 * Ignores key auto-repeats, IME composition, and modifier shortcuts.
 * Retained as a parity helper; App does not bind it globally until a
 * focus-safe native viewport path is verified.
 */
export function dispatchStudioShortcut(
  e: Pick<KeyEvent, "key" | "repeat" | "isComposing" | "modifiers">,
  bridge: ShortcutBridge,
  onApplied: () => void,
): boolean {
  if (
    e.repeat ||
    e.isComposing ||
    e.modifiers.control ||
    e.modifiers.alt ||
    e.modifiers.platform ||
    e.modifiers.altGraph
  ) {
    return false;
  }

  switch (e.key) {
    case "r":
    case "R":
      bridge.resetCamera();
      onApplied();
      return true;
    case "1":
      bridge.setStyleProfile("photoreal_pbr");
      onApplied();
      return true;
    case "2":
      bridge.setStyleProfile("stylized_pbr");
      onApplied();
      return true;
    case "3":
      bridge.setStyleProfile("anime_npr");
      onApplied();
      return true;
    case "w":
    case "W":
      bridge.toggleWireframe();
      onApplied();
      return true;
    case "p":
    case "P":
      bridge.cyclePosePreset();
      onApplied();
      return true;
    case " ":
      bridge.toggleWalk();
      onApplied();
      return true;
    default:
      return false;
  }
}
