import { Text, View } from "nsh";
import { Button } from "nsh/base";
import type {
  BuiltinAccessoryKit, BuiltinMannequin, SceneCommand, SceneCut, SceneLighting, StudioSnapshot,
} from "./types";

const BODIES: ReadonlyArray<[BuiltinMannequin, string]> = [
  ["cc0_female_standard", "标准女性"], ["cc0_female_generic", "精修关节"],
  ["cc0_female_athletic", "运动体态"],
];
const CUTS: ReadonlyArray<[SceneCut, string]> = [
  ["ankle", "踝袜"], ["knee_high", "及膝"], ["over_knee", "过膝"],
  ["thigh_high", "大腿袜"], ["pantyhose", "连裤袜"],
];
const LIGHTS: ReadonlyArray<[SceneLighting, string]> = [
  ["fashion_softbox", "柔光"], ["warm_rim", "暖逆光"], ["high_key", "高亮"],
  ["dramatic_dark", "暗调"], ["anime_key", "二次元"], ["studio_cobalt", "影棚钴蓝"],
];
const KITS: ReadonlyArray<[BuiltinAccessoryKit, string]> = [
  ["french_garter", "法式吊袜带"], ["tech_harness_chain", "机能腿环链"],
  ["lolita_frill_bow", "洛丽塔花边结"], ["ballet_lacing", "芭蕾交叉系带"],
];

function SceneButton(props: { id: string; label: string; selected?: boolean; onPress: () => void }) {
  return <Button testID={props.id} selected={props.selected ?? false} onPress={props.onPress}
    style={{ paddingHorizontal: 8, paddingVertical: 6, borderRadius: 6,
      backgroundColor: props.selected ? "#7c6cf0" : "#191c24" }}>
    <Text style={{ fontSize: 12, color: "#f0f2f8" }}>{props.label}</Text>
  </Button>;
}

function Heading(props: { label: string }) {
  return <Text style={{ color: "#f0f2f8", fontSize: 12, fontWeight: "600" }}>{props.label}</Text>;
}

export function ScenePanel(props: {
  snapshot: StudioSnapshot;
  error: string | null;
  dispatch: (command: SceneCommand) => void;
}) {
  const recipe = () => props.snapshot.recipe;
  const bundled = () => recipe().body_mesh_path == null && !recipe().body_mesh_required && recipe().body_input == null;
  return <View testID="scene-panel" style={{ padding: 12, gap: 8, borderRadius: 10, backgroundColor: "#20242f" }}>
    <Heading label="内置场景与人台" />
    <Text testID="scene-body-status" style={{ color: "#b6bdcc", fontSize: 11 }}>
      {bundled() ? "内置 CC0 人台" : "当前为外部人台或待重新导入"}
    </Text>
    <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
      {BODIES.map(([id, label]) => <SceneButton id={`scene-body-${id}`} label={label}
        selected={bundled() && recipe().pose.mannequin === id}
        onPress={() => props.dispatch({ op: "choose_builtin", mannequin: id })} />)}
    </View>
    <Heading label="版型" />
    <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
      {CUTS.map(([id, label]) => <SceneButton id={`scene-cut-${id}`} label={label}
        selected={recipe().silhouette.cut_type === id}
        onPress={() => props.dispatch({ op: "set_cut", cut: id })} />)}
    </View>
    <Text testID="scene-cut-end" style={{ color: "#b6bdcc", fontSize: 11 }}>
      {`袜口位置 ${recipe().silhouette.s_end.toFixed(3)}`}
    </Text>
    <Heading label="影棚灯光" />
    <Text style={{ color: "#b6bdcc", fontSize: 11 }}>内置 IBL 预设；本面板不导入或移除外部 HDRI。</Text>
    <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
      {LIGHTS.map(([id, label]) => <SceneButton id={`scene-light-${id}`} label={label}
        selected={recipe().style.lighting === id}
        onPress={() => props.dispatch({ op: "set_lighting", lighting: id })} />)}
    </View>
    <Heading label="配饰套装" />
    <Text style={{ color: "#b6bdcc", fontSize: 11 }}>选择套装会替换当前配饰。</Text>
    <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
      {KITS.map(([id, label]) => <SceneButton id={`scene-kit-${id}`} label={label}
        onPress={() => props.dispatch({ op: "apply_kit", id })} />)}
      <SceneButton id="scene-clear-accessories" label="清除配饰"
        onPress={() => props.dispatch({ op: "clear_accessories" })} />
    </View>
    <Text testID="scene-accessories" style={{ color: "#b6bdcc", fontSize: 11 }}>
      {`配饰 ${recipe().accessories?.length ?? 0} · 当前 ${props.snapshot.selected_accessory ?? "无"}`}
    </Text>
    <Text testID="scene-stats" style={{ color: "#b6bdcc", fontSize: 11 }}>{props.snapshot.stats_detail}</Text>
    {props.snapshot.body_mesh_error && <Text testID="scene-mesh-error" style={{ color: "#f1ac83", fontSize: 11 }}>{props.snapshot.body_mesh_error}</Text>}
    <Text testID="scene-status" style={{ color: "#b6bdcc", fontSize: 11 }}>{`最近操作状态：${props.snapshot.export_status}`}</Text>
    {props.error && <Text testID="scene-error" style={{ color: "#f1ac83", fontSize: 11 }}>{props.error}</Text>}
  </View>;
}
