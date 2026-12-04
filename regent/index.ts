/**
 * Regent, the Pi extension a hub runs in. It draws the board strip above
 * the input, and `/q` and `/ql` answer the waiting questions. Load it
 * with `pi -ne -e <path>/index.ts`. Read this file first, since it
 * registers each part of the extension.
 */
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { registerAnswerPath } from "./answer-path.ts";

/** Registers every part of the extension. Pi calls it once at load. */
export default function hubView(pi: ExtensionAPI): void {
  registerAnswerPath(pi);
}
