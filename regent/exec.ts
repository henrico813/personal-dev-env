/**
 * The `Exec` function that regent's files take to run a command, so
 * tests can fake it. Pi passes `pi.exec`; a host without Pi, such as the
 * OpenCode artifacts plugin, passes `makeProcessExec()`.
 */
import { execFile } from "node:child_process";

/** What one command run gives. */
export interface ExecResult { stdout: string; stderr: string; code: number; killed: boolean }

/**
 * Runs a command with no shell. A program that cannot start gives code
 * 1, and a run killed at its timeout gives `killed` true. `pi.exec`
 * throws once Pi has torn the extension down, so answer-path.ts turns a
 * throw into code 1 too.
 */
export type Exec = (command: string, args: string[], options?: { timeout?: number }) => Promise<ExecResult>;

/** Output past this many bytes ends the run, as `execFile` does by default at 1 MiB. */
const MAX_OUTPUT_BYTES = 16 * 1024 * 1024;

/**
 * Returns an `Exec` that runs each command as a child process and never
 * throws, as `pi.exec` behaves.
 *
 * @example
 * await makeProcessExec()("hub", ["board", "--json"], { timeout: 10_000 })
 */
export function makeProcessExec(): Exec {
  return (command, args, options) =>
    new Promise((resolve) => {
      execFile(command, args, { timeout: options?.timeout ?? 0, maxBuffer: MAX_OUTPUT_BYTES, encoding: "utf8" }, (error, stdout, stderr) => {
        if (error === null) return resolve({ stdout, stderr, code: 0, killed: false });
        const code = typeof error.code === "number" ? error.code : 1;
        // A program that cannot start leaves stderr empty, so its reason goes there.
        const why = stderr === "" ? error.message : stderr;
        resolve({ stdout, stderr: why, code, killed: error.killed === true });
      });
    });
}
