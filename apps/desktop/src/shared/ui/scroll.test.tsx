import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ScrollFrame } from "./scroll";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("a scrolling frame", () => {
  it("joins the tab order under its name only while something is out of view", () => {
    let measure = () => {};
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(callback: () => void) {
          measure = callback;
        }
        observe() {}
        disconnect() {}
      },
    );
    const width = vi.spyOn(Element.prototype, "scrollWidth", "get").mockReturnValue(900);
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(300);
    render(
      <ScrollFrame label="Reminders">
        <p>wide</p>
      </ScrollFrame>,
    );
    act(() => measure());
    expect(screen.getByRole("group", { name: "Reminders" }).tabIndex).toBe(0);
    width.mockReturnValue(300);
    act(() => measure());
    expect(screen.queryByRole("group")).toBeNull();
  });
});
