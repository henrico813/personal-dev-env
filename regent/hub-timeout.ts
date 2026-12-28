/**
 * Gives a hub bash call more time than the Claude bridge's 120 seconds, so a
 * long `hub handoff` is not cut off. Imports only types, so `node --test` runs it.
 */
import type { BashToolInput } from "@earendil-works/pi-coding-agent";

/** Seconds a `hub ` bash call with no `timeout` may run. */
const HUB_COMMAND_TIMEOUT = 300;

/** Sets `timeout` in place, since Pi runs the changed input and the Claude bridge keeps a set `timeout`. */
export function setHubCommandTimeout(input: BashToolInput): void {
  if (input.command.startsWith("hub ") && input.timeout === undefined) input.timeout = HUB_COMMAND_TIMEOUT;
}
