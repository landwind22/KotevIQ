import type { Requirement } from "../../bindings/schema";
import type { ChipLook } from "./chip";
import { GoIcon, IntermediateIcon, NoGoIcon, UnscoredIcon } from "./icons";

/** Shared word-shape-colour mapping for requirement compliance statuses across screens. */
export const REQUIREMENT_STATUS_LOOK: Record<Requirement["status"], ChipLook> = {
  extracted: { icon: UnscoredIcon, className: "text-ink-2 border-rule-strong border-dashed" },
  assigned: { icon: UnscoredIcon, className: "text-ink-2 border-rule-strong" },
  in_progress: { icon: IntermediateIcon, className: "text-mid border-mid" },
  met: { icon: GoIcon, className: "text-go border-go" },
  partly_met: { icon: IntermediateIcon, className: "text-mid border-mid" },
  not_met: { icon: NoGoIcon, className: "text-nogo border-nogo" },
  not_found: { icon: NoGoIcon, className: "text-nogo border-nogo" },
};
