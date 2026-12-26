import type { ComponentProps } from "react";
import { useId } from "react";
import { TextInput } from "./field";

const ZONES = Intl.supportedValuesOf("timeZone");

/** An IANA zone, typed or picked from the zones this PC knows, so a misspelt one is caught by eye. */
export function ZoneInput(props: Omit<ComponentProps<typeof TextInput>, "list" | "type">) {
  const listId = useId();
  return (
    <>
      <TextInput {...props} type="text" list={listId} autoComplete="off" autoCorrect="off" spellCheck={false} />
      <datalist id={listId}>
        {ZONES.map((zone) => (
          <option key={zone} value={zone} />
        ))}
      </datalist>
    </>
  );
}
