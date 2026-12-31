import { signal, Text, View } from "nsh";
import { Button } from "nsh/base";
import { ActionButton, Card, SwitchRow } from "../components/Card";
import { linearToHex } from "../components/ColorSwatches";
import { THEME } from "../theme";
import type {
  AccessoryCommand,
  AccessoryItemSnapshot,
  AccessoryPrimitiveKey,
  BuiltinAccessoryKit,
  StudioSnapshot,
  SymmetryMode,
} from "../types";
import { AccessoryInspector } from "./AccessoryInspector";

const ACCESSORY_KITS: ReadonlyArray<{ id: BuiltinAccessoryKit; label: string }> = [
  { id: "french_garter", label: "法式吊袜带" },
  { id: "tech_harness_chain", label: "机能腿环链" },
  { id: "lolita_frill_bow", label: "洛丽塔花边结" },
  { id: "ballet_lacing", label: "芭蕾交叉系带" },
];

const PRIMITIVE_PALETTE: ReadonlyArray<{ kind: AccessoryPrimitiveKey; label: string }> = [
  { kind: "leg_strap", label: "+ 腿环" },
  { kind: "garter_belt", label: "+ 吊袜带" },
  { kind: "cross_lacing", label: "+ 交叉系带" },
  { kind: "bow_ribbon", label: "+ 蝴蝶结" },
  { kind: "hardware", label: "+ 金属扣" },
  { kind: "chain_drape", label: "+ 链条" },
  { kind: "lace_frill", label: "+ 荷叶边" },
  { kind: "charm", label: "+ 挂坠" },
];

function symLabel(sym: SymmetryMode): string {
  switch (sym) {
    case "both_mirrored":
      return "双腿";
    case "left_only":
      return "左腿";
    case "right_only":
      return "右腿";
    case "waist_global":
      return "腰部";
  }
}

export function AccessoriesTab(props: {
  snapshot: StudioSnapshot;
  accessoriesError: string | null;
  dispatchAccessories: (command: AccessoryCommand) => void;
  onOpenKitDialog: () => void;
  onSaveKitDialog: () => void;
}) {
  const matSlotHardware = signal(false);

  const items = (): AccessoryItemSnapshot[] => props.snapshot.recipe.accessories ?? [];
  const selectedItem = (): AccessoryItemSnapshot | undefined => {
    const sel = props.snapshot.selected_accessory;
    if (!sel) return undefined;
    return items().find((it) => it.id === sel);
  };
  const selectedMeta = () => {
    const sel = props.snapshot.selected_accessory;
    if (!sel) return undefined;
    return props.snapshot.accessories_ui.find((m) => m.id === sel);
  };

  return (
    <View testID="accessories-tab" style={{ flexDirection: "column", gap: 10 }}>
      {/* 1. Preset Decoupling & Standalone Accessory Kits */}
      <Card testID="accessories-kit-card" title="预设解耦与配饰方案">
        <SwitchRow
          testID="acc-keep-on-preset"
          label="切换款式预设保留配饰"
          checked={props.snapshot.keep_accessories_on_preset}
          onToggle={() =>
            props.dispatchAccessories({
              op: "set_keep_on_preset",
              keep: !props.snapshot.keep_accessories_on_preset,
            })
          }
        />
        <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 5 }}>
          <ActionButton
            testID="acc-kit-open"
            label="加载方案…"
            onPress={() => {
              matSlotHardware.set(false);
              props.onOpenKitDialog();
            }}
          />
          <ActionButton
            testID="acc-kit-save"
            label="保存方案…"
            onPress={props.onSaveKitDialog}
          />
          <ActionButton
            testID="acc-clear-all"
            label="清空"
            onPress={() => {
              matSlotHardware.set(false);
              props.dispatchAccessories({ op: "clear_all" });
            }}
          />
        </View>
        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
          快捷起步包（仅替换配饰，不改丝袜）
        </Text>
        <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 5 }}>
          {ACCESSORY_KITS.map((kit) => (
            <ActionButton
              testID={`acc-kit-${kit.id}`}
              label={kit.label}
              onPress={() => {
                matSlotHardware.set(false);
                props.dispatchAccessories({ op: "apply_kit", id: kit.id });
              }}
            />
          ))}
        </View>
      </Card>

      {/* 2. Quick-Add Free-Form Component Palette */}
      <Card testID="accessories-palette-card" title="添加配饰组件">
        <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 5 }}>
          {PRIMITIVE_PALETTE.map((entry) => (
            <ActionButton
              testID={`acc-add-${entry.kind}`}
              label={entry.label}
              onPress={() => {
                matSlotHardware.set(false);
                props.dispatchAccessories({ op: "add_primitive", kind: entry.kind });
              }}
            />
          ))}
        </View>
      </Card>

      {/* 3. Reactive Layer Stack */}
      <Card
        testID="accessories-stack-card"
        title="配饰图层"
        right={
          <Text
            testID="acc-stack-count"
            style={{ fontSize: 10, color: THEME.textMuted }}
          >
            {`${items().length} 项`}
          </Text>
        }
      >
        {items().length === 0 ? (
          <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
            尚未添加配饰，点击上方按钮自由搭配。
          </Text>
        ) : (
          <View style={{ flexDirection: "column", gap: 5 }}>
            {items().map((item, idx) => {
              const isSelected = props.snapshot.selected_accessory === item.id;
              const isChild = item.anchor.mode === "attach_to";
              return (
                <View
                  testID={`acc-row-${item.id}`}
                  style={{
                    flexDirection: "row",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 5,
                    paddingHorizontal: 7,
                    paddingVertical: 5,
                    borderRadius: 6,
                    backgroundColor: isSelected ? THEME.bgAccentSoft : THEME.bgWell,
                    borderWidth: 1,
                    borderColor: isSelected ? THEME.bgAccent : THEME.borderSubtle,
                  }}
                >
                  <Button
                    testID={`acc-row-select-${item.id}`}
                    selected={isSelected}
                    accessibilityLabel={`${item.name} · ${symLabel(item.symmetry)}`}
                    onPress={() => {
                      matSlotHardware.set(false);
                      props.dispatchAccessories({ op: "select", id: item.id });
                    }}
                    style={{
                      flex: 1,
                      flexDirection: "row",
                      alignItems: "center",
                      gap: 5,
                    }}
                    activeStyle={{ opacity: 0.8 }}
                  >
                    {isChild && (
                      <Text style={{ fontSize: 10, color: THEME.textMuted }}>↳</Text>
                    )}
                    <View
                      style={{
                        width: 9,
                        height: 9,
                        borderRadius: 4.5,
                        backgroundColor: linearToHex(item.material.base_color),
                        borderWidth: 1,
                        borderColor: THEME.borderSubtle,
                      }}
                    />
                    <Text
                      style={{
                        fontSize: 11,
                        color: item.enabled ? THEME.textPrimary : THEME.textMuted,
                      }}
                    >
                      {`${item.name} · ${symLabel(item.symmetry)}`}
                    </Text>
                  </Button>

                  <View style={{ flexDirection: "row", alignItems: "center", gap: 3 }}>
                    <ActionButton
                      testID={`acc-row-vis-${item.id}`}
                      label="显"
                      compact
                      active={item.enabled}
                      onPress={() =>
                        props.dispatchAccessories({
                          op: "set_enabled",
                          id: item.id,
                          enabled: !item.enabled,
                        })
                      }
                    />
                    <ActionButton
                      testID={`acc-row-up-${item.id}`}
                      label="↑"
                      compact
                      onPress={() => {
                        if (idx > 0) {
                          props.dispatchAccessories({
                            op: "reorder",
                            id: item.id,
                            to_index: idx - 1,
                          });
                        }
                      }}
                    />
                    <ActionButton
                      testID={`acc-row-down-${item.id}`}
                      label="↓"
                      compact
                      onPress={() => {
                        if (idx + 1 < items().length) {
                          props.dispatchAccessories({
                            op: "reorder",
                            id: item.id,
                            to_index: idx + 1,
                          });
                        }
                      }}
                    />
                    <ActionButton
                      testID={`acc-row-dup-${item.id}`}
                      label="复"
                      compact
                      onPress={() => {
                        matSlotHardware.set(false);
                        props.dispatchAccessories({ op: "duplicate", id: item.id });
                      }}
                    />
                    <ActionButton
                      testID={`acc-row-del-${item.id}`}
                      label="删"
                      compact
                      onPress={() => {
                        matSlotHardware.set(false);
                        props.dispatchAccessories({ op: "delete", id: item.id });
                      }}
                    />
                  </View>
                </View>
              );
            })}
          </View>
        )}
      </Card>

      {props.accessoriesError && (
        <Text
          testID="accessories-error"
          style={{ fontSize: 10.5, color: THEME.error }}
        >
          {props.accessoriesError}
        </Text>
      )}

      {/* 4. Contextual Inspector for Selected Accessory */}
      {selectedItem() && (
        <AccessoryInspector
          item={selectedItem()!}
          meta={selectedMeta()}
          allItems={items()}
          matSlotHardware={matSlotHardware()}
          onChangeMatSlot={(hw) => matSlotHardware.set(hw)}
          dispatchAccessories={props.dispatchAccessories}
        />
      )}
    </View>
  );
}
