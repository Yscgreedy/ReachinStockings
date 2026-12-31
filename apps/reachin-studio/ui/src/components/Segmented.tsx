import { Text, View } from "nsh";
import { Button } from "nsh/base";
import { THEME } from "../theme";

export interface SegmentedOption<T extends string | number> {
  value: T;
  label: string;
  testID?: string;
}

export function Segmented<T extends string | number>(props: {
  testID?: string;
  options: ReadonlyArray<SegmentedOption<T>>;
  value: T | null;
  onChange: (value: T) => void;
  compact?: boolean;
  fullWidth?: boolean;
  wrap?: boolean;
}) {
  return (
    <View
      testID={props.testID}
      style={{
        flexDirection: "row",
        alignItems: "center",
        flexWrap: props.wrap ? "wrap" : "nowrap",
        gap: 2,
        padding: 2.5,
        borderRadius: 7,
        backgroundColor: THEME.bgWell,
        borderWidth: 1,
        borderColor: THEME.borderSubtle,
        width: props.fullWidth ? "100%" : undefined,
      }}
    >
      {props.options.map((opt) => (
        <Button
          testID={opt.testID}
          selected={props.value === opt.value}
          onPress={() => props.onChange(opt.value)}
          style={{
            flex: props.fullWidth ? 1 : undefined,
            alignItems: "center",
            justifyContent: "center",
            paddingHorizontal: props.compact ? 7 : 6,
            paddingVertical: props.compact ? 3.5 : 4.5,
            borderRadius: 5,
            backgroundColor:
              props.value === opt.value ? THEME.bgAccent : "transparent",
          }}
          activeStyle={{ opacity: 0.8 }}
        >
          <Text
            style={{
              fontSize: 11,
              fontWeight: "500",
              color:
                props.value === opt.value
                  ? THEME.textWhite
                  : THEME.textSecondary,
            }}
          >
            {opt.label}
          </Text>
        </Button>
      ))}
    </View>
  );
}
