import { createFileRoute } from "@tanstack/react-router";

import { VoicebankScreen } from "~/screens/voicebank-screen";

export const Route = createFileRoute("/_studio/voicebank")({
  component: VoicebankScreen,
});
