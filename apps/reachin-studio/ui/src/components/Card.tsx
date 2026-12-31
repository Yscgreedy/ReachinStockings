import { type JSX, signal, Text, View } from "nsh";
import { Button } from "nsh/base";
import { THEME } from "../theme";

export function Card(props: {
  testID?: string;
  title?: string;
  right?: JSX.Element;
  children?: JSX.Element | JSX.Element[];
}) {
  return (
    <View
      testID={props.testID}
      style={{
        flexDirection: "column",
        gap: 9,
        padding: 11,
        borderRadius: 9,
        backgroundColor: THEME.bgCard,
        borderWidth: 1,
        borderColor: THEME.borderSubtle,
      }}
    >
      {(props.title || props.right) && (
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 8,
          }}
        >
          {props.title && (
            <Text style={{ fontSize: 11.5, fontWeight: "600", color: THEME.textSecondary }}>
              {props.title}
            </Text>
          )}
          {props.right}
        </View>
      )}
      {props.children}
    </View>
  );
}

export function CollapsibleCard(props: {
  testID?: string;
  toggleTestID?: string;
  title: string;
  badge?: string;
  defaultOpen?: boolean;
  open?: boolean;
  onToggle?: (next: boolean) => void;
  children?: JSX.Element | JSX.Element[];
}) {
  const internalOpen = signal(props.defaultOpen ?? false);
  const isOpen = () => (props.open !== undefined ? props.open : internalOpen());
  const toggle = () => {
    const next = !isOpen();
    if (props.onToggle) {
      props.onToggle(next);
    } else {
      internalOpen.set(next);
    }
  };

  return (
    <View
      testID={props.testID}
      style={{
        flexDirection: "column",
        borderRadius: 9,
        backgroundColor: THEME.bgCard,
        borderWidth: 1,
        borderColor: THEME.borderSubtle,
      }}
    >
      <Button
        testID={props.toggleTestID}
        accessibilityLabel={props.title}
        selected={isOpen()}
        onPress={toggle}
        style={{
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          paddingHorizontal: 11,
          paddingVertical: 9,
        }}
        activeStyle={{ opacity: 0.8 }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
          <Text style={{ fontSize: 11, color: THEME.textMuted }}>
            {isOpen() ? "▾" : "▸"}
          </Text>
          <Text style={{ fontSize: 11.5, fontWeight: "600", color: THEME.textSecondary }}>
            {props.title}
          </Text>
        </View>
        {props.badge && (
          <Text style={{ fontSize: 10, fontWeight: "500", color: THEME.textMuted }}>
            {props.badge}
          </Text>
        )}
      </Button>
      {isOpen() && (
        <View
          style={{
            flexDirection: "column",
            gap: 8,
            paddingHorizontal: 11,
            paddingBottom: 11,
            paddingTop: 8,
            borderTopWidth: 1,
            borderColor: THEME.borderSubtle,
          }}
        >
          {props.children}
        </View>
      )}
    </View>
  );
}

export function ActionButton(props: {
  testID?: string;
  label: string;
  active?: boolean;
  variant?: "default" | "accent";
  compact?: boolean;
  onPress: () => void;
}) {
  return (
    <Button
      testID={props.testID}
      selected={props.active ?? false}
      onPress={props.onPress}
      style={{
        paddingHorizontal: props.compact ? 8 : 9,
        paddingVertical: props.compact ? 3.5 : 4.5,
        borderRadius: 6,
        borderWidth: 1,
        borderColor:
          props.variant === "accent"
            ? THEME.bgAccentBorder
            : props.active
              ? THEME.bgAccent
              : THEME.borderSubtle,
        backgroundColor:
          props.variant === "accent"
            ? THEME.bgAccent
            : props.active
              ? THEME.bgAccentSoft
              : THEME.bgHover,
      }}
      activeStyle={{ opacity: 0.78 }}
    >
      <Text
        style={{
          fontSize: 11,
          fontWeight: props.variant === "accent" ? "600" : "500",
          color:
            props.variant === "accent" || props.active
              ? THEME.textWhite
              : THEME.textPrimary,
        }}
      >
        {props.label}
      </Text>
    </Button>
  );
}

export function SwitchRow(props: {
  testID?: string;
  label: string;
  checked: boolean;
  onToggle: () => void;
}) {
  return (
    <Button
      testID={props.testID}
      accessibilityLabel={props.label}
      selected={props.checked}
      onPress={props.onToggle}
      style={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        paddingVertical: 3,
      }}
      activeStyle={{ opacity: 0.8 }}
    >
      <Text style={{ fontSize: 11.5, color: THEME.textPrimary }}>{props.label}</Text>
      <View
        style={{
          width: 34,
          height: 18,
          paddingHorizontal: 2,
          borderRadius: 9,
          flexDirection: "row",
          alignItems: "center",
          borderWidth: 1,
          borderColor: props.checked ? THEME.bgAccent : THEME.borderSubtle,
          backgroundColor: props.checked ? THEME.bgAccent : THEME.bgWell,
        }}
      >
        <View style={{ width: props.checked ? 14 : 0 }} />
        <View
          style={{
            width: 14,
            height: 14,
            borderRadius: 7,
            backgroundColor: THEME.thumbFill,
          }}
        />
      </View>
    </Button>
  );
}
