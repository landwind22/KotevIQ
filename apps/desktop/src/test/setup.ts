import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";

// A busy computer can need more than the library's one second to show the next screen. A test that
// waits for something that never comes still fails, only later.
configure({ asyncUtilTimeout: 10_000 });

// jsdom has no scrolling; the router restores scroll position on each navigation.
window.scrollTo = () => {};

afterEach(cleanup);
