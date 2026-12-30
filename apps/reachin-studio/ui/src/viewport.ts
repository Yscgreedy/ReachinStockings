import { gpuView } from "nsh";
import type { ViewportStats } from "./types";

export interface ReachinViewportProps {
  /** Stable host session ID registered in `SessionStore`. */
  sessionId: number;
}

export interface ReachinViewportEvents {
  /** Mesh/body stats emitted by `NshStockingAdapter::render`. */
  stats: ViewportStats;
}

/**
 * Native `wgpu 30` viewport bound to the `"reachin.viewport"` `GpuRenderer`.
 * Children render directly above the 3D surface as composited HUD overlays.
 */
export const ReachinViewport = gpuView<
  ReachinViewportProps,
  ReachinViewportEvents
>("reachin.viewport", {
  props: ["sessionId"],
  events: ["stats"],
});
