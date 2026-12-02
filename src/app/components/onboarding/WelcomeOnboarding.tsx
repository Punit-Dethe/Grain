import type { CSSProperties } from "react";
import { useTranslation } from "react-i18next";
import { ArrowRight, Keyboard, Mic, Sparkles } from "lucide-react";
import grainMark from "../../branding/grain-mark.png";
import { OnboardingLayout } from "./OnboardingLayout";

interface WelcomeOnboardingProps {
  onStart: () => void;
}

/** First-run greeting: what Grain is, and the three short steps ahead. */
export default function WelcomeOnboarding({ onStart }: WelcomeOnboardingProps) {
  const { t } = useTranslation();
  const steps = [
    { id: "microphone", icon: Mic },
    { id: "models", icon: Sparkles },
    { id: "shortcuts", icon: Keyboard },
  ] as const;
  return (
    <OnboardingLayout
      step={null}
      hideBrand
      footer={
        <>
          <span>{t("onboarding.setup.welcome.footerHint")}</span>
          <button
            type="button"
            className="onboarding-primary"
            onClick={onStart}
          >
            {t("onboarding.setup.welcome.start")}
            <ArrowRight aria-hidden="true" />
          </button>
        </>
      }
    >
      <section className="onboarding-step onboarding-welcome-step">
        <img
          className="onboarding-welcome-mark grain-mark"
          src={grainMark}
          alt=""
        />
        <div className="onboarding-heading">
          <h1>{t("onboarding.setup.welcome.title")}</h1>
          <p>{t("onboarding.setup.welcome.description")}</p>
        </div>
        <ol className="onboarding-welcome-steps">
          {steps.map(({ id, icon: Icon }, index) => (
            <li key={id} style={{ "--i": index } as CSSProperties}>
              <span className="onboarding-welcome-icon" aria-hidden="true">
                <Icon />
              </span>
              <span>
                <strong>
                  {t(`onboarding.setup.welcome.steps.${id}.title`)}
                </strong>
                <small>
                  {t(`onboarding.setup.welcome.steps.${id}.description`)}
                </small>
              </span>
            </li>
          ))}
        </ol>
      </section>
    </OnboardingLayout>
  );
}
