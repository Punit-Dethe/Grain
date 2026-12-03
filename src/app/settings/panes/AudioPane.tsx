import { useTranslation } from "react-i18next";
import { AudioFeedback } from "@/components/settings/AudioFeedback";
import { ChannelSelector } from "@/components/settings/ChannelSelector";
import { MicrophoneSelector } from "@/components/settings/MicrophoneSelector";
import { MuteWhileRecording } from "@/components/settings/MuteWhileRecording";
import { OutputDeviceSelector } from "@/components/settings/OutputDeviceSelector";
import { VolumeSlider } from "@/components/settings/VolumeSlider";
import { SettingsGroup } from "@/components/ui/SettingsGroup";
import { useSettings } from "@/hooks/useSettings";

/**
 * [GRAIN] Audio — what Grain listens to, and what you hear back.
 *
 * Both halves used to sit at the bottom of General, below the capture keys and
 * the AI switches, which is a long way to scroll for "which microphone is it
 * using?" — the most common question in the whole settings pane.
 */
export function AudioPane() {
  const { t } = useTranslation();
  const { audioFeedbackEnabled } = useSettings();

  return (
    <div className="max-w-4xl w-full mx-auto space-y-7">
      <SettingsGroup
        title={t("ui2.settings.groups.input")}
        info={t("ui2.settings.groups.inputInfo")}
      >
        <MicrophoneSelector descriptionMode="tooltip" grouped />
        <ChannelSelector descriptionMode="tooltip" grouped />
        <MuteWhileRecording descriptionMode="tooltip" grouped />
      </SettingsGroup>

      {/* One output for every sound Grain plays, so it is not gated on the
          feedback chimes being on. */}
      <SettingsGroup
        title={t("ui2.settings.groups.output")}
        info={t("ui2.settings.groups.outputInfo")}
      >
        <OutputDeviceSelector descriptionMode="tooltip" grouped />
      </SettingsGroup>

      <SettingsGroup
        title={t("ui2.settings.groups.feedback")}
        info={t("ui2.settings.groups.feedbackInfo")}
      >
        <AudioFeedback descriptionMode="tooltip" grouped />
        <VolumeSlider disabled={!audioFeedbackEnabled} />
      </SettingsGroup>
    </div>
  );
}
