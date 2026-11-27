// Settings → Appearance → Audio and video: skip amounts, autoplay and the
// transcript view. Synced to the account like the other preferences. Speed
// and volume are set in the player itself.

import { t } from "../../i18n";
import {
  autoplayVideo,
  SKIP_BACK,
  SKIP_FORWARD,
  setAutoplayVideo,
  setSkipBack,
  setSkipForward,
  setTranscriptMode,
  skipBack,
  skipForward,
  type TranscriptMode,
  transcriptMode,
} from "../../lib/prefs";
import { Choice, SwitchRow } from "../settings/controls";

const seconds = (n: number) => t("settings.seconds", { n });

export default function PlaybackSettings() {
  return (
    <section class="settings-section" aria-labelledby="playback-h">
      <h2 id="playback-h">{t("settings.playback")}</h2>
      <Choice<number>
        label={t("settings.skip_back")}
        value={skipBack()}
        onChange={setSkipBack}
        options={SKIP_BACK.map((n) => ({ value: n, label: seconds(n) }))}
      />
      <Choice<number>
        label={t("settings.skip_forward")}
        value={skipForward()}
        onChange={setSkipForward}
        options={SKIP_FORWARD.map((n) => ({ value: n, label: seconds(n) }))}
      />
      <Choice<TranscriptMode>
        label={t("settings.transcript_view")}
        value={transcriptMode()}
        onChange={setTranscriptMode}
        options={[
          { value: "full", label: t("transcript.full") },
          { value: "line", label: t("transcript.current_line") },
        ]}
      />
      <SwitchRow label={t("settings.autoplay_video")} checked={autoplayVideo()} onChange={setAutoplayVideo} />
    </section>
  );
}
