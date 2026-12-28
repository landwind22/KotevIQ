import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { reloadForANewVersion } from "./new-version";

const reload = vi.fn();
const missingFile = () => window.dispatchEvent(new Event("vite:preloadError", { cancelable: true }));

reloadForANewVersion(reload);

beforeEach(() => {
  vi.useFakeTimers({ now: Date.UTC(2026, 11, 28) });
  sessionStorage.clear();
  reload.mockClear();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("reloads_once_when_the_file_of_a_screen_is_gone_and_again_only_after_a_minute", () => {
  missingFile();
  missingFile();
  expect(reload).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(61_000);
  missingFile();
  expect(reload).toHaveBeenCalledTimes(2);
});

it("does_not_reload_without_a_connection_or_without_a_place_to_count", () => {
  vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
  missingFile();
  vi.restoreAllMocks();
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("blocked", "SecurityError");
  });
  missingFile();
  expect(reload).not.toHaveBeenCalled();
});
