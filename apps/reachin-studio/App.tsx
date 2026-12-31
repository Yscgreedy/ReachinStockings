import {
  type MouseEvent,
  mount,
  type PressEvent,
  signal,
  Scroll,
  Text,
  View,
  type WheelEvent,
} from "nsh";
import { Button as BaseButton, Slider } from "nsh/base";
import { Window } from "nsh/desktop";
import { StudioBridge } from "reachin/studio";
import type {
  MaterialOverrideCommand,
  SceneCommand,
  StudioSnapshot,
  SyncStatsResult,
  ViewportStats,
  WearCommand,
  WearDispatchResult,
} from "./ui/src/types";
import { MaterialPanel } from "./ui/src/MaterialPanel";
import { ScenePanel } from "./ui/src/ScenePanel";
import { WearPanel } from "./ui/src/WearPanel";
import { applyCameraDrag, ReachinViewport } from "./ui/src/viewport";

const SESSION_KEY = "studio-main";
const CAMERA_PRESETS: ReadonlyArray<{ index: number; label: string }> = [
  { index: 0, label: "正面" },
  { index: 1, label: "3/4" },
  { index: 2, label: "侧面" },
  { index: 3, label: "背面" },
  { index: 4, label: "特写" },
  { index: 5, label: "纱线" },
];
const QUICK_DENIERS = [15, 20, 40, 80, 120] as const;

// A new JS wrapper reuses the controller in the same Rust host.
const bridge = StudioBridge.attachOrCreate(SESSION_KEY);

function ActionButton(props: {
  label: string;
  active?: boolean;
  onPress: () => void;
}) {
  return (
    <BaseButton
      onPress={props.onPress}
      selected={props.active ?? false}
      style={{
        paddingHorizontal: 10,
        paddingVertical: 6,
        borderRadius: 6,
        backgroundColor: props.active ? "#7c6cf0" : "#20242f",
        borderWidth: 1,
        borderColor: props.active ? "#9b8ff5" : "#2a2f3d",
      }}
      activeStyle={{ opacity: 0.78 }}
    >
      <Text style={{ fontSize: 12, fontWeight: "600", color: "#f0f2f8" }}>
        {props.label}
      </Text>
    </BaseButton>
  );
}

function App() {
  const initialSnap = bridge.snapshot() as StudioSnapshot;
  const snapshot = signal<StudioSnapshot>(initialSnap);
  const activeCamera = signal(initialSnap.active_camera);
  const recipeRev = signal(bridge.recipeRevision);
  const cameraRev = signal(bridge.cameraRevision);
  const lastStats = signal<ViewportStats | null>(null);
  const materialOpen = signal(false);
  const materialError = signal<string | null>(null);
  const sceneOpen = signal(false);
  const sceneError = signal<string | null>(null);
  const wearOpen = signal(false);
  const wearError = signal<string | null>(null);

  const dispatchWear = (command: WearCommand) => {
    try {
      const result = bridge.wearDispatch(command) as WearDispatchResult;
      snapshot.set({ ...snapshot(), wear: result.wear });
      wearError.set(result.ok ? null : result.error);
    } catch (error) {
      // Protocol failures still refresh from the native controller; no JS wear model.
      snapshot.set(bridge.snapshot() as StudioSnapshot);
      wearError.set(String(error));
    }
  };

  let dragging = false;
  let lastX = 0;
  let lastY = 0;
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;

  const syncRevisions = () => {
    recipeRev.set(bridge.recipeRevision);
    cameraRev.set(bridge.cameraRevision);
  };

  const setSnapshot = (next: StudioSnapshot) => {
    snapshot.set(next);
    activeCamera.set(next.active_camera);
  };

  const pullSyncStats = () => {
    const res = bridge.syncStats() as SyncStatsResult;
    if (res.changed) {
      setSnapshot(res.snapshot);
    }
    syncRevisions();
  };

  const scheduleStatsSync = () => {
    if (debounceTimer !== null) {
      clearTimeout(debounceTimer);
    }
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      pullSyncStats();
    }, 80);
  };

  // Idempotent 250ms mount fallback in case the initial GPU stats event arrived early.
  setTimeout(pullSyncStats, 250);

  const refreshSnapshot = () => {
    setSnapshot(bridge.snapshot() as StudioSnapshot);
    syncRevisions();
    scheduleStatsSync();
  };

  const dispatchMaterial = (command: MaterialOverrideCommand) => {
    try {
      setSnapshot(bridge.materialOverrideDispatch(command) as StudioSnapshot);
      materialError.set(null);
    } catch (error) {
      setSnapshot(bridge.snapshot() as StudioSnapshot);
      materialError.set(String(error));
    }
    syncRevisions();
    scheduleStatsSync();
  };

  const dispatchScene = (command: SceneCommand) => {
    try {
      setSnapshot(bridge.sceneDispatch(command) as StudioSnapshot);
      sceneError.set(null);
    } catch (error) {
      setSnapshot(bridge.snapshot() as StudioSnapshot);
      sceneError.set(String(error));
    }
    syncRevisions();
    scheduleStatsSync();
  };

  const applyDenier = (next: number) => {
    bridge.setManualDenier(next);
    refreshSnapshot();
  };

  const handlePressDown = (e: PressEvent) => {
    dragging = true;
    lastX = e.position.x;
    lastY = e.position.y;
  };

  const handleMouseMove = (e: MouseEvent) => {
    if (!dragging && e.pressedButton == null) return;
    const dx = e.position.x - lastX;
    const dy = e.position.y - lastY;
    lastX = e.position.x;
    lastY = e.position.y;
    const pan = e.modifiers.shift === true;
    if (applyCameraDrag(bridge, pan, dx, dy, () => activeCamera.set(null))) {
      syncRevisions();
    }
  };

  const stopDrag = () => {
    dragging = false;
  };

  const handleWheel = (e: WheelEvent) => {
    const dy = e.deltaMode === "lines" ? e.delta.y * 18.0 : e.delta.y;
    bridge.zoom(dy);
    syncRevisions();
  };

  const denier = () => Math.round(snapshot().recipe.textile.denier);
  const hudStatus = () => {
    const live = lastStats();
    if (live) {
      if (live.body_mesh_error) return `Mesh error: ${live.body_mesh_error}`;
      if (live.body_mesh_pending) return "网格更新中…";
      return `LOD0 ${live.lod0_tris} tris (${live.lod0_quads} quads) · LOD1 ${live.lod1_tris} · LOD2 ${live.lod2_tris}`;
    }
    return snapshot().stats_compact;
  };

  return (
    <View
      style={{
        flex: 1,
        flexDirection: "row",
        backgroundColor: "#12141a",
      }}
    >
      {/* Left: Live 3D wgpu Viewport + Translucent HUD Overlay */}
      <View
        testID="viewport"
        style={{ flex: 1, position: "relative" }}
        onPressDown={handlePressDown}
        onMouseMove={handleMouseMove}
        onMouseUp={stopDrag}
        onMouseLeave={stopDrag}
        onWheel={handleWheel}
      >
        <ReachinViewport
          sessionId={bridge.sessionId}
          onStats={(payload) => {
            lastStats.set(payload);
            pullSyncStats();
          }}
          style={{ flex: 1 }}
        >
          <View
            testID="hud"
            style={{
              position: "absolute",
              top: 12,
              left: 12,
              padding: 12,
              borderRadius: 10,
              backgroundColor: "rgba(18, 20, 26, 0.80)",
              borderWidth: 1,
              borderColor: "rgba(148, 163, 184, 0.24)",
              gap: 4,
            }}
          >
            <Text style={{ fontSize: 13, fontWeight: "700", color: "#f0f2f8" }}>
              ReachinStockings Studio · Hybrid TSX
            </Text>
            <Text style={{ fontSize: 12, color: "#b6bdcc" }}>
              {hudStatus()}
            </Text>
            <Text style={{ fontSize: 11, color: "#9b8ff5" }}>
              {`Denier: ${denier()}D · recipe_rev=${recipeRev()} · cam_rev=${cameraRev()}`}
            </Text>
          </View>
        </ReachinViewport>
      </View>

      {/* Right: Scrollable Inspector Rail */}
      <Scroll
        testID="inspector"
        contentStyle={{ padding: 14, gap: 12 }}
        style={{
          width: 340,
          backgroundColor: "#191c24",
          borderLeftWidth: 1,
          borderColor: "#2a2f3d",
        }}
      >
        <View style={{ gap: 2 }}>
          <Text style={{ fontSize: 15, fontWeight: "700", color: "#f0f2f8" }}>
            ReachinStockings Studio
          </Text>
          <Text style={{ fontSize: 11, color: "#7d8596" }}>
            {`Session #${bridge.sessionId} · 拖拽旋转 · Shift+拖拽平移 · 滚轮缩放`}
          </Text>
        </View>

        <View
          style={{
            padding: 12,
            borderRadius: 10,
            backgroundColor: "#20242f",
            gap: 8,
          }}
        >
          <View
            style={{
              flexDirection: "row",
              justifyContent: "space-between",
              alignItems: "center",
            }}
          >
            <Text style={{ fontSize: 13, fontWeight: "600", color: "#f0f2f8" }}>
              光学旦数 Denier
            </Text>
            <Text style={{ fontSize: 13, fontWeight: "700", color: "#9b8ff5" }}>
              {`${denier()}D`}
            </Text>
          </View>

          <Slider
            value={denier()}
            min={5}
            max={180}
            step={1}
            accessibilityLabel="Optical Denier"
            onChange={({ value }) => applyDenier(value as number)}
            style={{ height: 28 }}
            trackStyle={{
              height: 6,
              borderRadius: 3,
              backgroundColor: "#2a2f3d",
            }}
            rangeStyle={{
              height: 6,
              borderRadius: 3,
              backgroundColor: "#7c6cf0",
            }}
            thumbStyle={{
              width: 16,
              height: 16,
              borderRadius: 8,
              backgroundColor: "#f0f2f8",
            }}
          />

          <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
            {QUICK_DENIERS.map((d) => (
              <ActionButton
                label={`${d}D`}
                active={denier() === d}
                onPress={() => applyDenier(d)}
              />
            ))}
          </View>
        </View>

        <View
          style={{
            padding: 12,
            borderRadius: 10,
            backgroundColor: "#20242f",
            gap: 8,
          }}
        >
          <Text style={{ fontSize: 13, fontWeight: "600", color: "#f0f2f8" }}>
            相机视角 Camera Viewpoints
          </Text>
          <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
            {CAMERA_PRESETS.map((vp) => (
              <ActionButton
                label={vp.label}
                active={activeCamera() === vp.index}
                onPress={() => {
                  bridge.setCameraViewpoint(vp.index);
                  refreshSnapshot();
                }}
              />
            ))}
            <ActionButton
              label="Reset Camera"
              onPress={() => {
                bridge.resetCamera();
                refreshSnapshot();
              }}
            />
          </View>
        </View>
        <ActionButton label={materialOpen() ? "关闭 OpenPBR 材质" : "OpenPBR 材质"}
          active={materialOpen()} onPress={() => materialOpen.set(!materialOpen())} />
        {materialOpen() && <MaterialPanel textile={snapshot().recipe.textile} effective={snapshot().openpbr}
          error={materialError()} dispatch={dispatchMaterial} />}
        <ActionButton label={sceneOpen() ? "关闭内置场景" : "内置场景"}
          active={sceneOpen()} onPress={() => sceneOpen.set(!sceneOpen())} />
        {sceneOpen() && <ScenePanel snapshot={snapshot()} error={sceneError()} dispatch={dispatchScene} />}
        <ActionButton label={wearOpen() ? "关闭静态穿着回放" : "静态穿着回放"}
          active={wearOpen()} onPress={() => wearOpen.set(!wearOpen())} />
        {wearOpen() && <WearPanel wear={snapshot().wear} bridgeError={wearError()} dispatch={dispatchWear} />}
      </Scroll>
    </View>
  );
}

mount(() => (
  <Window
    id="main"
    title="ReachinStockings Studio"
    defaultSize={{ width: 1360, height: 860 }}
  >
    {App}
  </Window>
));
