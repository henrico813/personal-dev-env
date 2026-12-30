/**
 * Renames the hub's process from `pi` to `regent` at its first prompt, so `ps`
 * tells a hub from a plain Pi session. Imports only types, so `node --test` runs it.
 *
 * Herdr lists a pane as a Pi agent only if it sees a process named `pi` when
 * the hub starts, and `herdr agent start` fails without it. So the rename waits
 * for the first prompt, and an idle hub that no one has prompted still shows `pi`.
 */
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

/** The part of `process` this changes, so a test can pass a stand-in. */
export type TitledProcess = { title: string };

/** Renames `proc` to `regent` when the first prompt starts a turn. */
export function registerProcessTitle(pi: Pick<ExtensionAPI, "on">, proc: TitledProcess = process): void {
  pi.on("before_agent_start", () => {
    proc.title = "regent";
  });
}
