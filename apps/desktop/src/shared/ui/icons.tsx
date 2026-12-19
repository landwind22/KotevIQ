// Shape carries meaning alongside the word, so no state relies on colour alone.
import type { ReactNode } from "react";

function Svg({ children, size = 16 }: { children: ReactNode; size?: number | undefined }) {
  return (
    <svg
      aria-hidden="true"
      focusable="false"
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      className="shrink-0"
    >
      {children}
    </svg>
  );
}

export const GoIcon = () => (
  <Svg>
    <circle cx="8" cy="8" r="6.5" />
    <path d="M5 8.2l2 2 4-4.4" />
  </Svg>
);

export const IntermediateIcon = () => (
  <Svg>
    <circle cx="8" cy="8" r="6.5" />
    <path d="M8 1.5a6.5 6.5 0 0 1 0 13z" fill="currentColor" />
  </Svg>
);

export const NoGoIcon = () => (
  <Svg>
    <circle cx="8" cy="8" r="6.5" />
    <path d="M5.6 5.6l4.8 4.8M10.4 5.6l-4.8 4.8" />
  </Svg>
);

export const BlockedIcon = ({ size }: { size?: number } = {}) => (
  <Svg size={size}>
    <path d="M5.3 1.5h5.4l3.8 3.8v5.4l-3.8 3.8H5.3l-3.8-3.8V5.3z" />
    <path d="M4.5 8h7" strokeWidth="2.2" />
  </Svg>
);

export const UnscoredIcon = () => (
  <Svg>
    <circle cx="8" cy="8" r="6.5" strokeDasharray="2.4 2.2" />
  </Svg>
);

export const ExternalIcon = () => (
  <Svg>
    <path d="M9.5 2.5h4v4M13.5 2.5L7.5 8.5M12 9.5v4h-9.5V4h4" />
  </Svg>
);

export const PageIcon = () => (
  <Svg>
    <path d="M4 1.5h5.5l3 3v10H4z" />
    <path d="M9.5 1.5v3h3M6 8h4.5M6 10.5h4.5" />
  </Svg>
);

export const AiDraftIcon = () => (
  <Svg>
    <path d="M8 1.5 14.5 8 8 14.5 1.5 8z" />
    <circle cx="8" cy="8" r="2" />
  </Svg>
);

export const AlertIcon = () => (
  <Svg>
    <path d="M8 2 14.5 13.5h-13z" />
    <path d="M8 6.2v3.3M8 11.5h.01" />
  </Svg>
);

export const SearchIcon = () => (
  <Svg>
    <circle cx="7" cy="7" r="4.8" />
    <path d="m10.8 10.8 3.2 3.2" />
  </Svg>
);

export const LockIcon = () => (
  <Svg>
    <rect x="3.2" y="7.2" width="9.6" height="6.8" rx="1" />
    <path d="M5.5 7.2V5.3a2.5 2.5 0 0 1 5 0v1.9" />
  </Svg>
);
