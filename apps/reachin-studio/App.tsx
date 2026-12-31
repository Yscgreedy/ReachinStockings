import {
  cleanup,
  type MouseEvent,
  mount,
  type PressEvent,
  Scroll,
  signal,
  View,
  type WheelEvent,
} from "nsh";
import { Window } from "nsh/desktop";
import { StudioBridge } from "reachin/studio";
import { Segmented } from "./ui/src/components/Segmented";
import { BottomDock } from "./ui/src/shell/BottomDock";
import { TopHeader } from "./ui/src/shell/TopHeader";
import { AccessoriesTab } from "./ui/src/tabs/AccessoriesTab";
import { BodyTab } from "./ui/src/tabs/BodyTab";
import { ExportTab } from "./ui/src/tabs/ExportTab";
import { MaterialTab } from "./ui/src/tabs/MaterialTab";
import { StyleTab } from "./ui/src/tabs/StyleTab";
import { INSPECTOR_TABS, INSPECTOR_WIDTH, THEME } from "./ui/src/theme";
import type {
  AccessoryCommand,
  BodyCommand,
  DialogResult,
  DeferredDraftGuard,
  DeferredDraftControls,
  DeferredStageCommand,
  ExportCommand,
  InspectorTabId,
  MaterialCommand,
  MaterialOverrideCommand,
  SceneCommand,
  StudioSnapshot,
  StyleCommand,
  SyncStatsResult,
  TensionCurveData,
  ViewportStats,
  WearCommand,
  WearDispatchResult,
  YarnCrossSectionData,
} from "./ui/src/types";
import { applyCameraDrag, ReachinViewport } from "./ui/src/viewport";

const SESSION_KEY = "studio-main";

// A new JS wrapper reuses the controller in the same Rust host.
const bridge = StudioBridge.attachOrCreate(SESSION_KEY);

function App() {
  const initialSnap = bridge.snapshot() as StudioSnapshot;
  const snapshot = signal<StudioSnapshot>(initialSnap);
  const activeTab = signal<InspectorTabId>("style");
  const activeCamera = signal(initialSnap.active_camera);
  const recipeRev = signal(bridge.recipeRevision);
  const cameraRev = signal(bridge.cameraRevision);
  const lastStats = signal<ViewportStats | null>(null);
  const turntableOn = signal(false);
  const styleError = signal<string | null>(null);
  const materialError = signal<string | null>(null);
  const materialTabError = signal<string | null>(null);
  const accessoriesError = signal<string | null>(null);
  const bodyError = signal<string | null>(null);
  const exportError = signal<string | null>(null);
  const sceneError = signal<string | null>(null);
  const wearError = signal<string | null>(null);
  const yarnCrossSection = signal<YarnCrossSectionData>(
    bridge.getYarnCrossSection() as YarnCrossSectionData,
  );
  const tensionCurve = signal<TensionCurveData>(
    bridge.getTensionCurve() as TensionCurveData,
  );

  let dragging = false;
  let lastX = 0;
  let lastY = 0;
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;
  let turntableTimer: ReturnType<typeof setInterval> | null = null;
  let mountSyncTimer: ReturnType<typeof setTimeout> | null = null;

  const syncRevisions = () => {
    recipeRev.set(bridge.recipeRevision);
    cameraRev.set(bridge.cameraRevision);
  };

  const syncCharts = () => {
    yarnCrossSection.set(bridge.getYarnCrossSection() as YarnCrossSectionData);
    tensionCurve.set(bridge.getTensionCurve() as TensionCurveData);
  };

  const setSnapshot = (next: StudioSnapshot) => {
    snapshot.set(next);
    activeCamera.set(next.active_camera);
    syncCharts();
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
  mountSyncTimer = setTimeout(() => {
    mountSyncTimer = null;
    pullSyncStats();
  }, 250);

  const stopTurntable = () => {
    if (turntableTimer !== null) {
      clearInterval(turntableTimer);
      turntableTimer = null;
    }
    turntableOn.set(false);
  };

  const toggleTurntable = () => {
    if (turntableOn()) {
      stopTurntable();
      return;
    }
    turntableOn.set(true);
    turntableTimer = setInterval(() => {
      bridge.stepTurntable(0.014);
      syncRevisions();
    }, 33);
  };

  cleanup(() => {
    cancelActiveDeferred();
    stopTurntable();
    if (debounceTimer !== null) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    if (mountSyncTimer !== null) {
      clearTimeout(mountSyncTimer);
      mountSyncTimer = null;
    }
  });

  const refreshSnapshot = () => {
    setSnapshot(bridge.snapshot() as StudioSnapshot);
    syncRevisions();
    scheduleStatsSync();
  };

  const dispatchStyle = (command: StyleCommand) => {
    if (!cancelActiveDeferred()) return;
    try {
      setSnapshot(bridge.styleDispatch(command) as StudioSnapshot);
      styleError.set(null);
    } catch (error) {
      setSnapshot(bridge.snapshot() as StudioSnapshot);
      styleError.set(String(error));
    }
    syncRevisions();
    scheduleStatsSync();
  };

  const dispatchMaterial = (command: MaterialOverrideCommand) => {
    if (!cancelActiveDeferred()) return;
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

  // One owner-scoped staged draft at a time. Native guard validation occurs
  // under the controller lock; snapshots and chart DTOs are still authoritative.
  type DraftLease = {
    owner: string;
    expected: DeferredDraftGuard;
    restore: StudioSnapshot["industrial_draft"];
    committed: StudioSnapshot["recipe"]["industrial"];
  };
  let draftLease: DraftLease | null = null;
  const dispatchMaterialNative = (
    command: MaterialCommand, accepted?: (snap: StudioSnapshot) => void,
  ): boolean => {
    try {
      const result = bridge.materialDispatch(command) as StudioSnapshot;
      accepted?.(result); // record the exact owned native result before UI refresh
      setSnapshot(result);
      materialTabError.set(null);
      return true;
    } catch (error) {
      setSnapshot(bridge.snapshot() as StudioSnapshot);
      materialTabError.set(String(error));
      return false;
    } finally {
      syncRevisions();
      scheduleStatsSync();
    }
  };

  const cancelActiveDeferred = (owner?: string): boolean => {
    const lease = draftLease;
    if (!lease || (owner !== undefined && lease.owner !== owner)) return true;
    draftLease = null;
    return dispatchMaterialNative({
      op: "cancel_staged_industrial_draft", expected: lease.expected,
      restore: lease.restore, committed: lease.committed,
    });
  };

  const deferred: DeferredDraftControls = {
    stage(owner: string, command: DeferredStageCommand, begin: boolean): boolean {
      if (activeTab() !== "material") return false;
      // A late move/release cannot start a new lease after cancellation.
      if (!begin && draftLease?.owner !== owner) return false;
      if (begin && draftLease && !cancelActiveDeferred()) return false;
      if (!draftLease) {
        const base = snapshot();
        draftLease = {
          owner, expected: { recipe_revision: recipeRev(), draft: base.industrial_draft },
          restore: base.industrial_draft, committed: base.recipe.industrial,
        };
      }
      const lease = draftLease;
      const ok = dispatchMaterialNative({ ...command, expected: lease.expected }, (accepted) => {
        // Native staging cannot increment the recipe revision; retain the
        // verified prior revision, not a potentially newer sampled getter.
        lease.expected = { recipe_revision: lease.expected.recipe_revision, draft: accepted.industrial_draft };
      });
      if (!ok) {
        const error = materialTabError();
        cancelActiveDeferred(owner);
        materialTabError.set(error ?? "工业草稿暂存失败");
      }
      return ok;
    },
    commit(owner: string): boolean {
      const lease = draftLease;
      if (!lease || lease.owner !== owner || activeTab() !== "material") return false;
      const ok = dispatchMaterialNative({
        op: "commit_staged_industrial_draft", expected: lease.expected,
      }, () => { draftLease = null; });
      if (!ok) {
        const error = materialTabError();
        cancelActiveDeferred(owner);
        materialTabError.set(error ?? "工业草稿提交失败");
      }
      return ok;
    },
    cancel(owner: string) { cancelActiveDeferred(owner); },
    cancelActive() { cancelActiveDeferred(); },
  };

  const dispatchMaterialTab = (command: MaterialCommand): boolean => {
    if (!cancelActiveDeferred()) return false;
    return dispatchMaterialNative(command);
  };
  const changeTab = (tab: InspectorTabId) => {
    if (activeTab() !== tab) cancelActiveDeferred();
    activeTab.set(tab);
  };

  const handleOpenHdri = () => {
    if (!cancelActiveDeferred()) return;
    bridge
      .openHdriDialog()
      .then((res) => {
        const result = res as DialogResult;
        if (result?.snapshot) {
          setSnapshot(result.snapshot);
        }
        syncRevisions();
        scheduleStatsSync();
      })
      .catch(() => {
        refreshSnapshot();
      });
  };

  const dispatchAccessories = (command: AccessoryCommand) => {
    if (!cancelActiveDeferred()) return;
    try {
      setSnapshot(bridge.accessoriesDispatch(command) as StudioSnapshot);
      accessoriesError.set(null);
    } catch (error) {
      setSnapshot(bridge.snapshot() as StudioSnapshot);
      accessoriesError.set(String(error));
    }
    syncRevisions();
    scheduleStatsSync();
  };

  const dispatchBody = (command: BodyCommand) => {
    if (!cancelActiveDeferred()) return;
    try {
      setSnapshot(bridge.bodyDispatch(command) as StudioSnapshot);
      bodyError.set(null);
    } catch (error) {
      setSnapshot(bridge.snapshot() as StudioSnapshot);
      bodyError.set(String(error));
    }
    syncRevisions();
    scheduleStatsSync();
  };

  const dispatchExport = (command: ExportCommand) => {
    if (!cancelActiveDeferred()) return;
    try {
      setSnapshot(bridge.exportDispatch(command) as StudioSnapshot);
      exportError.set(null);
    } catch (error) {
      setSnapshot(bridge.snapshot() as StudioSnapshot);
      exportError.set(String(error));
    }
    syncRevisions();
    scheduleStatsSync();
  };

  const runDialog = (task: () => Promise<unknown>) => {
    if (!cancelActiveDeferred()) return;
    task()
      .then((res) => {
        const result = res as DialogResult;
        if (result?.snapshot) {
          setSnapshot(result.snapshot);
        }
        syncRevisions();
        scheduleStatsSync();
      })
      .catch(() => {
        refreshSnapshot();
      });
  };

  const handleOpenExportFolder = () => runDialog(() => bridge.openExportFolderDialog());
  const handleOpenRecipe = () => runDialog(() => bridge.openRecipeDialog());
  const handleSaveRecipe = () => runDialog(() => bridge.saveRecipeDialog());
  const handleOpenFrozenProduct = () => runDialog(() => bridge.openFrozenProductDialog());

  const handleOpenAccessoryKit = () => {
    if (!cancelActiveDeferred()) return;
    bridge
      .openAccessoryKitDialog()
      .then((res) => {
        const result = res as DialogResult;
        if (result?.snapshot) {
          setSnapshot(result.snapshot);
        }
        syncRevisions();
        scheduleStatsSync();
      })
      .catch(() => {
        refreshSnapshot();
      });
  };

  const handleSaveAccessoryKit = () => {
    if (!cancelActiveDeferred()) return;
    bridge
      .saveAccessoryKitDialog()
      .then((res) => {
        const result = res as DialogResult;
        if (result?.snapshot) {
          setSnapshot(result.snapshot);
        }
        syncRevisions();
        scheduleStatsSync();
      })
      .catch(() => {
        refreshSnapshot();
      });
  };

  const dispatchScene = (command: SceneCommand) => {
    if (!cancelActiveDeferred()) return;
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

  const applyDenier = (next: number) => {
    if (!cancelActiveDeferred()) return;
    bridge.setManualDenier(next);
    refreshSnapshot();
  };

  const handleImportBody = () => {
    if (!cancelActiveDeferred()) return;
    bridge
      .openBodyImportDialog()
      .then((res) => {
        const result = res as DialogResult;
        if (result?.snapshot) {
          setSnapshot(result.snapshot);
        }
        syncRevisions();
        scheduleStatsSync();
      })
      .catch(() => {
        refreshSnapshot();
      });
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

  const statsText = () => {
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
      testID="studio-root"
      style={{
        flex: 1,
        flexDirection: "row",
        backgroundColor: THEME.bgCanvas,
      }}
    >
      {/* Left Column: TopHeader + Live 3D wgpu Viewport + BottomDock */}
      <View style={{ flex: 1, flexDirection: "column" }}>
        <TopHeader
          snapshot={snapshot()}
          activeCamera={activeCamera()}
          recipeRev={recipeRev()}
          cameraRev={cameraRev()}
          statsText={statsText()}
          turntableOn={turntableOn()}
          onSelectCamera={(index) => {
            bridge.setCameraViewpoint(index);
            refreshSnapshot();
          }}
          onResetCamera={() => {
            bridge.resetCamera();
            refreshSnapshot();
          }}
          onToggleTurntable={toggleTurntable}
          onImportBody={handleImportBody}
          onJumpExport={() => changeTab("export")}
        />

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
          />
        </View>

        <BottomDock
          pose={snapshot().recipe.pose.preset}
          animateWalk={snapshot().recipe.pose.animate_walk}
          lighting={snapshot().recipe.style.lighting}
          onSelectPose={(preset) =>
            dispatchStyle({ op: "set_pose_preset", preset })
          }
          onToggleWalk={() =>
            dispatchStyle({
              op: "set_animate_walk",
              enabled: !snapshot().recipe.pose.animate_walk,
            })
          }
          onSelectLighting={(lighting) =>
            dispatchStyle({ op: "set_lighting", lighting })
          }
        />
      </View>

      {/* Right Column: Pinned 404px 5-Tab Inspector */}
      <View
        style={{
          width: INSPECTOR_WIDTH,
          flexDirection: "column",
          backgroundColor: THEME.bgPanel,
          borderLeftWidth: 1,
          borderColor: THEME.borderSubtle,
        }}
      >
        <View
          testID="inspector-tab-bar"
          style={{
            paddingHorizontal: 11,
            paddingVertical: 8,
            borderBottomWidth: 1,
            borderColor: THEME.borderSubtle,
          }}
        >
          <Segmented
            fullWidth
            options={INSPECTOR_TABS.map((t) => ({
              value: t.id,
              label: t.label,
              testID: `tab-${t.id}`,
            }))}
            value={activeTab()}
            onChange={changeTab}
          />
        </View>

        <Scroll
          testID="inspector"
          style={{ flex: 1 }}
          contentStyle={{ padding: 11, gap: 10 }}
        >
          {activeTab() === "style" && (
            <StyleTab
              snapshot={snapshot()}
              styleError={styleError()}
              sceneError={sceneError()}
              onApplyDenier={applyDenier}
              dispatchStyle={dispatchStyle}
              dispatchScene={dispatchScene}
            />
          )}
          {activeTab() === "material" && (
            <MaterialTab
              snapshot={snapshot()}
              yarnCrossSection={yarnCrossSection()}
              tensionCurve={tensionCurve()}
              materialError={materialError()}
              materialTabError={materialTabError()}
              dispatchMaterial={dispatchMaterialTab}
              deferred={deferred}
              dispatchOverride={dispatchMaterial}
              onOpenHdri={handleOpenHdri}
            />
          )}
          {activeTab() === "accessories" && (
            <AccessoriesTab
              snapshot={snapshot()}
              accessoriesError={accessoriesError()}
              dispatchAccessories={dispatchAccessories}
              onOpenKitDialog={handleOpenAccessoryKit}
              onSaveKitDialog={handleSaveAccessoryKit}
            />
          )}
          {activeTab() === "body" && (
            <BodyTab
              snapshot={snapshot()}
              bodyError={bodyError()}
              wearError={wearError()}
              dispatchBody={dispatchBody}
              dispatchWear={dispatchWear}
              onImportBody={handleImportBody}
            />
          )}
          {activeTab() === "export" && (
            <ExportTab
              snapshot={snapshot()}
              exportError={exportError()}
              dispatchExport={dispatchExport}
              onOpenExportFolder={handleOpenExportFolder}
              onOpenRecipe={handleOpenRecipe}
              onSaveRecipe={handleSaveRecipe}
              onOpenFrozenProduct={handleOpenFrozenProduct}
            />
          )}
        </Scroll>
      </View>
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
