import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// jsdom has no scrolling; the router restores scroll position on each navigation.
window.scrollTo = () => {};

afterEach(cleanup);
