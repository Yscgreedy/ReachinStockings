import { Text, View } from "nsh";
import { Button, Input } from "nsh/base";
import type { WearCommand, WearSnapshot } from "./types";

const PATH_LABELS = ["单腿包目录", "分区请求 JSON", "穿着快照 JSON"] as const;
// WearSession accepts at most 64 timeline commands. Unlike JS's MAX_SAFE_INTEGER
// this step is exactly representable on every host and safely clamps in Rust.
const TIMELINE_LIMIT = 64;

function WearButton(props: {
  id: string;
  label: string;
  active?: boolean;
  onPress: () => void;
}) {
  return (
    <Button
      testID={props.id}
      onPress={props.onPress}
      selected={props.active ?? false}
      style={{
        paddingHorizontal: 8, paddingVertical: 6, borderRadius: 6,
        backgroundColor: props.active ? "#7c6cf0" : "#191c24",
      }}
    >
      <Text style={{ color: "#f0f2f8", fontSize: 12 }}>{props.label}</Text>
    </Button>
  );
}

function WearField(props: {
  id: string;
  label: string;
  value: string;
  change: (value: string) => void;
}) {
  return (
    <View style={{ gap: 2 }}>
      <Text style={{ color: "#b6bdcc", fontSize: 11 }}>{props.label}</Text>
      <Input
        testID={props.id}
        accessibilityLabel={props.label}
        value={props.value}
        autoCorrect={false}
        autoCapitalize="none"
        onChange={({ value }) => props.change(value)}
        style={{
          height: 28, paddingHorizontal: 6, borderWidth: 1,
          borderColor: "#444c60", borderRadius: 4,
          color: "#f0f2f8", backgroundColor: "#191c24",
        }}
      />
    </View>
  );
}

export function WearPanel(props: {
  wear: WearSnapshot;
  bridgeError: string | null;
  dispatch: (command: WearCommand) => void;
}) {
  const send = (command: WearCommand) => () => props.dispatch(command);
  return (
    <View testID="wear-panel" style={{ padding: 12, gap: 8, borderRadius: 10, backgroundColor: "#20242f" }}>
      <Text style={{ fontSize: 13, fontWeight: "600", color: "#f0f2f8" }}>
        静态穿着目标回放（不修改视口）
      </Text>
      {PATH_LABELS.map((label, index) => (
        <WearField
          id={`wear-path-${index}`}
          label={label}
          value={props.wear.paths[index]}
          change={(value) => props.dispatch({ op: "set_path", index, value })}
        />
      ))}
      <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
        <WearButton id="wear-open" label="载入" onPress={send({ op: "open" })} />
        <WearButton id="wear-left" label="左腿" active={props.wear.selected === 0} onPress={send({ op: "select", index: 0 })} />
        <WearButton id="wear-right" label="右腿" active={props.wear.selected === 1} onPress={send({ op: "select", index: 1 })} />
      </View>
      <Text testID="wear-side" style={{ color: "#b6bdcc", fontSize: 11 }}>
        {`当前：${props.wear.selected === 0 ? "左腿" : "右腿"} · 左 ${props.wear.loaded[0] ? "已载入" : "未载入"} · 右 ${props.wear.loaded[1] ? "已载入" : "未载入"}`}
      </Text>
      <Text testID="wear-summary" style={{ color: "#f0f2f8", fontSize: 12 }}>{props.wear.summary}</Text>
      <Text testID="wear-quantities" style={{ color: "#b6bdcc", fontSize: 11 }}>{props.wear.quantities}</Text>
      <Text testID="wear-warnings" style={{ color: "#e3bd70", fontSize: 11 }}>{props.wear.warnings}</Text>
      <Text testID="wear-status" style={{ color: "#b6bdcc", fontSize: 11 }}>{props.bridgeError ?? props.wear.status}</Text>
      <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
        <WearButton id="wear-start" label="起点" onPress={send({ op: "step", delta: -TIMELINE_LIMIT })} />
        <WearButton id="wear-prev" label="上一步" onPress={send({ op: "step", delta: -1 })} />
        <WearButton id="wear-next" label="下一步" onPress={send({ op: "step", delta: 1 })} />
        <WearButton id="wear-end" label="末尾" onPress={send({ op: "step", delta: TIMELINE_LIMIT })} />
      </View>
      <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
        <WearButton id="wear-height-up" label="升高 10 mm" onPress={send({ op: "height_mm", delta: 10 })} />
        <WearButton id="wear-height-down" label="降低 10 mm" onPress={send({ op: "height_mm", delta: -10 })} />
        <WearButton id="wear-twist-minus" label="扭转 -5°" onPress={send({ op: "twist_deg", delta: -5 })} />
        <WearButton id="wear-twist-plus" label="扭转 +5°" onPress={send({ op: "twist_deg", delta: 5 })} />
        <WearButton id="wear-reset" label="恢复" onPress={send({ op: "reset" })} />
      </View>
      <WearField id="wear-command" label="命令 JSON" value={props.wear.command}
        change={(value) => props.dispatch({ op: "set_command", value })} />
      <WearButton id="wear-apply-command" label="追加命令" onPress={send({ op: "command" })} />
      <WearField id="wear-output" label="新输出文件路径" value={props.wear.output}
        change={(value) => props.dispatch({ op: "set_output", value })} />
      <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
        <WearButton id="wear-save-snapshot" label="保存快照" onPress={send({ op: "snapshot" })} />
        <WearButton id="wear-save-report" label="导出报告" onPress={send({ op: "report" })} />
      </View>
    </View>
  );
}
