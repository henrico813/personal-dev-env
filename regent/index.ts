/**
 * Regent, the Pi extension a hub runs in. It draws the board strip above
 * the input, `/q` and `/ql` answer the waiting questions, and `/help`
 * explains each feature. Load it with `pi -ne -e <path>/index.ts`. Read
 * this file first, since it registers each part of the extension.
 */
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { ANSWER_HELP } from "./answer-help.ts";
import { registerAnswerPath } from "./answer-path.ts";
import { registerHelp } from "./help.ts";

/** Registers every part of the extension. Pi calls it once at load. */
export default function hubView(pi: ExtensionAPI): void {
  registerAnswerPath(pi);
  registerHelp(pi, [...ANSWER_HELP]);
}
