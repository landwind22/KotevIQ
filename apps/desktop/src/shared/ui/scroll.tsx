import { type ReactNode, useEffect, useRef, useState } from "react";

/**
 * A sideways scroller a keyboard can reach. Chrome focuses a scroller by itself only when nothing
 * inside it takes focus, and Safari never does, so the frame becomes a named tab stop while its
 * content is wider than it is (WCAG 2.1.1) and adds no stop when everything fits.
 */
export function ScrollFrame({
  label,
  className = "",
  children,
}: {
  label: string;
  className?: string;
  children: ReactNode;
}) {
  const frame = useRef<HTMLDivElement>(null);
  const [overflows, setOverflows] = useState(false);
  useEffect(() => {
    const el = frame.current;
    if (el === null || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() =>
      setOverflows(el.scrollWidth > el.clientWidth || el.scrollHeight > el.clientHeight),
    );
    observer.observe(el);
    if (el.firstElementChild) observer.observe(el.firstElementChild);
    return () => observer.disconnect();
  }, []);
  return (
    <div
      ref={frame}
      className={`overflow-auto ${className}`.trim()}
      {...(overflows ? { role: "group", "aria-label": label, tabIndex: 0 } : {})}
    >
      {children}
    </div>
  );
}
