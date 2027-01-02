/**
 * Reads waiting artifacts via `hub artifacts --json`, saves decisions
 * via `hub artifacts decide`, and reads any artifact file with size,
 * text and secret-masking checks. Start with `readArtifactList`,
 * `saveArtifactDecision` and `readArtifact`.
 */
import { readFile, realpath, stat } from "node:fs/promises";
import { basename } from "node:path";
import type { Exec } from "./board.ts";
import { MARK, maskText } from "./secret-rules.js";
import type { Artifact, ArtifactList, ArtifactOwner, Decision, SavedDecision, SessionArtifacts } from "./artifacts.ts";

/** Timeout for `hub artifacts` list and decision calls. */
const HUB_ARTIFACTS_TIMEOUT_MS = 10_000;

/** A larger file is refused, since the reader holds every line in memory. */
const MAX_ARTIFACT_BYTES = 2_000_000;

/** Private key headers whose inner lines are redacted while keeping line counts exact. */
const PRIVATE_KEY_BEGIN = /-----BEGIN [A-Z ]*PRIVATE KEY-----/;
const PRIVATE_KEY_END = /-----END [A-Z ]*PRIVATE KEY-----/;

/** Reads waiting artifacts from `hub artifacts --json` and groups rows by session. */
export async function readArtifactList(exec: Exec): Promise<ArtifactList> {
  try {
    const result = await exec("hub", ["artifacts", "--json"], { timeout: HUB_ARTIFACTS_TIMEOUT_MS });
    if (result.killed) return { ok: false, step: "artifacts", message: "hub artifacts timed out" };
    if (result.code !== 0) {
      return { ok: false, step: "artifacts", message: describeExecError(result.stderr, "hub artifacts") };
    }
    const parsed = parseJson(result.stdout);
    const items = isRecord(parsed) ? parsed["artifacts"] : undefined;
    if (!Array.isArray(items)) {
      return { ok: false, step: "artifacts", message: "hub artifacts printed invalid JSON" };
    }
    const hasOwnSession = isRecord(parsed) && typeof parsed["own_session"] === "string";
    const ownSession = hasOwnSession ? (parsed["own_session"] as string) : null;
    return { ok: true, ownSession, sessions: groupArtifactsBySession(items) };
  } catch (error) {
    return { ok: false, step: "list", message: String(error) };
  }
}

/**
 * Records a decision in `hub`'s locked artifact store so concurrent hubs
 * never overwrite each other. Returns null on success or the error text.
 */
export async function saveArtifactDecision(
  exec: Exec,
  artifactId: string,
  decision: Decision,
  modifiedMs: number | null,
): Promise<string | null> {
  const args = ["artifacts", "decide", artifactId, decision];
  if (modifiedMs !== null) args.push("--modified-ms", String(Math.trunc(modifiedMs)));
  try {
    const result = await exec("hub", args, { timeout: HUB_ARTIFACTS_TIMEOUT_MS });
    if (result.killed) return "hub artifacts decide timed out";
    if (result.code !== 0) return describeExecError(result.stderr, "hub artifacts decide");
    return null;
  } catch (error) {
    return `cannot save decision (${String(error)})`;
  }
}

/**
 * Returns the newest change time across an artifact and its part pages
 * in milliseconds since 1970, or null when none can be read.
 */
export async function findNewestChange(artifact: Artifact): Promise<number | null> {
  const pages = [artifact, ...(artifact.parts ?? [])];
  const paths = pages.flatMap((page) => (page.source.kind === "file" ? [page.source.path] : []));
  const times = await Promise.all(
    paths.map((path) => stat(path).then((info) => Math.trunc(info.mtimeMs), () => null)),
  );
  const read = times.filter((time) => time !== null);
  return read.length === 0 ? null : Math.max(...read);
}

/** The lines of an artifact, or why it could not be read. */
export type ArtifactRead = { ok: true; lines: string[] } | { ok: false; message: string };

/**
 * Resolves `path`, refuses directories, files over 2 MB and binary files
 * with NUL bytes, masks secret values while keeping exact line numbers,
 * and cleans terminal control codes.
 */
export async function readArtifact(path: string): Promise<ArtifactRead> {
  let real: string;
  try {
    real = await realpath(path);
  } catch {
    return { ok: false, message: `${basename(path)} is gone` };
  }
  try {
    const info = await stat(real);
    if (!info.isFile()) return { ok: false, message: `${basename(path)} is not a file` };
    if (info.size > MAX_ARTIFACT_BYTES) {
      return { ok: false, message: `${basename(path)} is too large to read here` };
    }
    const raw = await readFile(real);
    if (raw.includes(0)) return { ok: false, message: `${basename(path)} is not text` };
    const text = raw.toString("utf8");
    // The newline that ends the last line starts no line of its own.
    const lines = text.replace(/\r?\n$/, "").split(/\r?\n/);
    return { ok: true, lines: maskAndCleanLines(lines) };
  } catch (error) {
    return { ok: false, message: `cannot read ${basename(path)} (${String(error)})` };
  }
}

/** Groups parsed JSON artifact rows into `SessionArtifacts` preserving their order. */
function groupArtifactsBySession(items: unknown[]): SessionArtifacts[] {
  const byKey = new Map<string, SessionArtifacts>();
  for (const raw of items) {
    const parsed = parseArtifactEntry(raw);
    if (parsed === null) continue;
    const key = `${parsed.owner}\0${parsed.session ?? ""}\0${parsed.card ?? ""}`;
    const existing = byKey.get(key);
    if (existing !== undefined) {
      existing.artifacts.push(parsed.artifact);
    } else {
      byKey.set(key, {
        name: parsed.session ?? "hub",
        session: parsed.session,
        owner: parsed.owner,
        card: parsed.card,
        artifacts: [parsed.artifact],
      });
    }
  }
  return [...byKey.values()];
}

/** Parses one JSON entry from `hub artifacts --json`, cleaning terminal controls. */
function parseArtifactEntry(
  raw: unknown,
): { session: string | null; owner: ArtifactOwner; card: string | null; artifact: Artifact } | null {
  if (!isRecord(raw)) return null;
  const id = typeof raw["id"] === "string" ? cleanLine(raw["id"]) : null;
  const label = typeof raw["title"] === "string" ? cleanLine(raw["title"]) : null;
  const kind = typeof raw["kind"] === "string" ? cleanLine(raw["kind"]) : null;
  const path = typeof raw["path"] === "string" ? raw["path"] : null;
  const hasCore = id !== null && label !== null && kind !== null && path !== null;
  if (!hasCore) return null;
  const stored = raw["stored"] === true;
  const owner: ArtifactOwner = raw["owner"] === "worker" ? "worker" : "hub";
  const session = typeof raw["session"] === "string" ? cleanLine(raw["session"]) : null;
  const card = typeof raw["card"] === "string" ? cleanLine(raw["card"]) : null;
  const missing = typeof raw["missing"] === "string" ? cleanLine(raw["missing"]) : null;
  const modified = typeof raw["modified_ms"] === "number" ? raw["modified_ms"] : undefined;
  const source: Artifact["source"] =
    missing !== null ? { kind: "missing", reason: missing } : { kind: "file", path, stored, modified };
  const decision = parseSavedDecision(raw["decision"]);
  const waiting = raw["waiting"] === true;
  const parts = parseArtifactParts(raw["parts"], id, kind, stored, decision, waiting);
  const artifact: Artifact = {
    id,
    kind,
    label,
    source,
    ...(parts.length > 0 ? { parts } : {}),
    decision,
    waiting,
  };
  return { session, owner, card, artifact };
}

/** Parses optional sibling part pages from a JSON artifact entry. */
function parseArtifactParts(
  raw: unknown,
  parentId: string,
  kind: string,
  stored: boolean,
  decision: SavedDecision | null,
  waiting: boolean,
): Artifact[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((item, index): Artifact[] => {
    const isObject = isRecord(item);
    const hasTitle = isObject && typeof item["title"] === "string";
    const hasPath = isObject && typeof item["path"] === "string";
    if (!hasTitle || !hasPath) return [];
    return [
      {
        id: `${parentId}-p${index + 1}`,
        kind,
        label: cleanLine(item["title"] as string),
        source: { kind: "file", path: item["path"] as string, stored },
        decision,
        waiting,
      },
    ];
  });
}

/** Parses a decision object from `hub artifacts --json`. */
function parseSavedDecision(raw: unknown): SavedDecision | null {
  if (!isRecord(raw)) return null;
  const state = raw["state"];
  const isDecision = state === "approved" || state === "rejected";
  const atRaw = typeof raw["at"] === "string" ? Date.parse(raw["at"]) : Number.NaN;
  const hasValidTime = !Number.isNaN(atRaw);
  if (!isDecision || !hasValidTime) return null;
  const modified = typeof raw["modified_ms"] === "number" ? raw["modified_ms"] : null;
  return { decision: state, at: atRaw, modified };
}

/**
 * Masks secrets and cleans control characters one line at a time so
 * line numbers stay exact for line comments, including multi-line
 * private key blocks.
 */
function maskAndCleanLines(lines: string[]): string[] {
  let inPrivateKey = false;
  return lines.map((line) => {
    if (PRIVATE_KEY_BEGIN.test(line)) {
      const endsSameLine = PRIVATE_KEY_END.test(line);
      inPrivateKey = !endsSameLine;
      return cleanLine(maskText(line));
    }
    if (inPrivateKey) {
      if (PRIVATE_KEY_END.test(line)) {
        inPrivateKey = false;
        return cleanLine(line);
      }
      return MARK;
    }
    return cleanLine(maskText(line));
  });
}

/** Replaces tabs with two spaces and every other control character with `?`. */
function cleanLine(line: string): string {
  return line.replace(/\t/g, "  ").replace(/[\x00-\x1f\x7f-\x9f]/g, "?");
}

/** Returns a command's last stderr line without the `hub: ` prefix, or that it failed. */
function describeExecError(stderr: string, command: string): string {
  const lines = stderr
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
  return lines.at(-1)?.replace(/^hub: /, "") ?? `${command} failed`;
}

/** Parses JSON, or returns undefined for text that is not JSON. */
function parseJson(text: string): unknown {
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
}

/** Reports whether a value is a plain object, so its fields can be read. */
function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
