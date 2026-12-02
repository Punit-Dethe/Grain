import { useCallback, useState } from "react";
import { useSettings } from "@/hooks/useSettings";
import { useTranslation } from "react-i18next";
import { Check, ChevronLeft, Loader2 } from "lucide-react";
import { ShortcutInput } from "@/components/settings/ShortcutInput";
import { OnboardingLayout } from "./OnboardingLayout";
import { prefersReducedMotion } from "./motion";
import { commands } from "@/bindings";
import { toast } from "sonner";

interface ShortcutsOnboardingProps {
  onBack: () => void;
  onComplete: () => void;
  shortcutIds: string[];
}
export default function ShortcutsOnboarding({
  onBack,
  onComplete,
  shortcutIds,
}: ShortcutsOnboardingProps) {
  const { t } = useTranslation();
  const { isUpdating, isLoading } = useSettings();
  const [recordingId, setRecordingId] = useState<string | null>(null);
  const [finishing, setFinishing] = useState(false);
  const [finished, setFinished] = useState(false);
  const handleRecordingChange = useCallback(
    (id: string, recording: boolean) => {
      setRecordingId((current) =>
        recording ? id : current === id ? null : current,
      );
    },
    [],
  );
  const busy =
    finishing ||
    finished ||
    isLoading ||
    recordingId !== null ||
    shortcutIds.some((id) => isUpdating(`binding_${id}`));
  const finish = async () => {
    if (busy) return;
    setFinishing(true);
    try {
      const result = await commands.completeOnboarding();
      if (result.status === "error") throw new Error(result.error);
      // Setup is saved. Let the confirmation land for a beat before the app
      // takes over; reduced motion skips the pause.
      setFinished(true);
      await new Promise((resolve) =>
        setTimeout(resolve, prefersReducedMotion() ? 0 : 650),
      );
      onComplete();
    } catch (error) {
      console.error("Failed to finish setup:", error);
      toast.error(
        t(
          "onboarding.setup.shortcuts.finishError",
          "Could not save setup. Please try again.",
        ),
      );
    } finally {
      setFinishing(false);
    }
  };
  return (
    <OnboardingLayout
      step={2}
      footer={
        <>
          <button
            type="button"
            className="onboarding-back"
            onClick={onBack}
            disabled={busy}
          >
            <ChevronLeft aria-hidden="true" />
            {t("onboarding.setup.back")}
          </button>
          <button
            type="button"
            className={
              finished ? "onboarding-primary is-finished" : "onboarding-primary"
            }
            onClick={() => void finish()}
            disabled={busy}
            aria-live="polite"
          >
            {t(
              finished
                ? "onboarding.setup.shortcuts.finished"
                : "onboarding.setup.shortcuts.finish",
            )}
            {finishing && !finished ? (
              <Loader2 className="spin" aria-hidden="true" />
            ) : (
              <Check aria-hidden="true" />
            )}
          </button>
        </>
      }
    >
      <section className="onboarding-step onboarding-shortcuts-step">
        <div className="onboarding-heading">
          <h1>{t("onboarding.setup.shortcuts.title")}</h1>
          <p>{t("onboarding.setup.shortcuts.description")}</p>
        </div>
        <div className="onboarding-shortcut-editor">
          <div className="onboarding-shortcut-list">
            {shortcutIds.map((id) => (
              <ShortcutInput
                key={id}
                shortcutId={id}
                descriptionMode="inline"
                grouped
                onRecordingChange={handleRecordingChange}
                disabled={recordingId !== null && recordingId !== id}
              />
            ))}
          </div>
        </div>
        <p className="onboarding-support-note">
          {t("onboarding.setup.shortcuts.settingsNote")}
        </p>
      </section>
    </OnboardingLayout>
  );
}
