import { type RefObject, useId } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../shared/ui/button";
import { Field, TextArea } from "../../shared/ui/field";
import { GoIcon, NoGoIcon } from "../../shared/ui/icons";
import { InlineAlert } from "../../shared/ui/notice";

/** The decision on one suggestion. A text goes into the bid only with a reason, which its lead reads later. */
export function DecisionForm({
  acceptable,
  rejectable,
  decided,
  busy,
  reason,
  reasonRef,
  reasonMissing,
  onReason,
  onDecide,
  onTakeBack,
}: {
  acceptable: boolean;
  rejectable: boolean;
  decided: boolean;
  busy: boolean;
  reason: string;
  reasonRef: RefObject<HTMLTextAreaElement | null>;
  reasonMissing: boolean;
  onReason: (reason: string) => void;
  onDecide: (accepted: boolean) => void;
  onTakeBack: () => void;
}) {
  const { t } = useTranslation();
  const missingId = useId();
  return (
    <div className="flex flex-col gap-3 border-rule border-t pt-3">
      {!decided && rejectable && (
        <>
          <Field
            label={t("polish.reason.label")}
            hint={t("polish.reason.hint")}
            refusedBy={reasonMissing ? missingId : undefined}
          >
            <TextArea
              ref={reasonRef}
              rows={2}
              maxLength={200}
              value={reason}
              onChange={(event) => onReason(event.target.value)}
            />
          </Field>
          <InlineAlert id={missingId} message={reasonMissing ? t("polish.reason.missing") : null} />
        </>
      )}
      <div className="flex flex-wrap items-center gap-3">
        <Button disabled={!acceptable || busy || decided} onClick={() => onDecide(true)}>
          <GoIcon />
          {t("polish.accept")}
        </Button>
        <Button disabled={!rejectable || busy} onClick={() => onDecide(false)}>
          <NoGoIcon />
          {t("polish.reject")}
        </Button>
        {decided && (
          <Button disabled={busy} onClick={onTakeBack}>
            {t("polish.takeBack")}
          </Button>
        )}
      </div>
    </div>
  );
}
