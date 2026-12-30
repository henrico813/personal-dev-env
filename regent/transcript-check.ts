/**
 * Tells whether pi-claude-bridge would fail a prompt on a Claude transcript
 * whose every line parses. A failed write, such as on a full disk, can drop
 * a record that later records name as their parent. Read `isTranscriptBroken`
 * first.
 */

/** The slots of a Pi history that the bridge saved, with the transcript record each one became. */
export interface Recording {
  uuids: (string | null)[];
  cuttable: boolean[];
}

/** The fields of a transcript record that the bridge's cut reads. */
interface TranscriptRecord {
  type: string;
  uuid: string | undefined;
  /** A string, or null on the chain's root, and undefined when the line has neither. */
  parentUuid: string | null | undefined;
  /** Whether the record carries a `queued_command` attachment, a message sent while Claude worked. */
  queued: boolean;
  /** The queued message's own uuid, on an attachment record. */
  queuedSource: string | undefined;
  /** How many content blocks the record's message holds. */
  blockCount: number;
}

/** A failure the bridge's cut would throw, so a bug in this module shows as an error instead. */
class BridgeCutError extends Error {}

/** Records the bridge leaves out of the transcript it reads. */
const AUDIT_TYPES = new Set(["api-request", "api-request-shape", "api-request-blob"]);

/** Record types that can sit on the parent chain. */
const CHAIN_TYPES = new Set(["user", "assistant", "attachment", "system"]);

/**
 * Says whether the bridge may fail a prompt on a transcript, because a cut
 * it may make in `recording` throws. A chain record whose parent the file
 * lacks also counts, since the bridge rejects every cut before it. The cut
 * follows `resolveCut` and
 * `resolveRecordingCut` in pi-claude-bridge 0.13.3
 * `src/session-transcript.ts`, which throw "absent from the transcript",
 * "not on the primary parent chain" and "later pi content". The bridge cuts
 * where Pi's history first differs from the recording, so this tries every
 * slot the recording marks cuttable.
 */
export function isTranscriptBroken(jsonl: string, recording: Recording | null): boolean {
  const records = readRecords(jsonl);
  const chain = new Map(records.filter(isChainRecord).map((record) => [record.uuid, record]));
  const hasMissingParent = (record: TranscriptRecord) => typeof record.parentUuid === "string" && !chain.has(record.parentUuid);
  if (records.filter(isChainRecord).some(hasMissingParent)) return true;
  if (recording === null) return false;
  try {
    tryEveryCut(records, chain, recording);
    return false;
  } catch (error) {
    if (error instanceof BridgeCutError) return true;
    throw error;
  }
}

/** Throws where the bridge's `resolveRecordingCut` would throw for some cuttable slot. */
function tryEveryCut(records: TranscriptRecord[], chain: Map<string, TranscriptRecord>, recording: Recording): void {
  const primaryChain = findPrimaryChain(records, chain);
  const positions = recording.uuids.map((uuid) => (uuid === null ? -1 : findBoundary(records, uuid)));
  // The earliest position of any slot from i on, so each cut checks all its later slots in one lookup.
  const firstLater = new Array<number>(positions.length + 1).fill(Infinity);
  for (let i = positions.length - 1; i >= 0; i--) {
    firstLater[i] = positions[i] >= 0 ? Math.min(positions[i], firstLater[i + 1]) : firstLater[i + 1];
  }
  let lastKept = -1;
  let absent: string | null = null;
  for (let count = 1; count <= positions.length; count++) {
    const uuid = recording.uuids[count - 1];
    const isAbsent = uuid !== null && positions[count - 1] < 0;
    if (isAbsent) absent ??= uuid;
    lastKept = Math.max(lastKept, positions[count - 1]);
    if (!recording.cuttable[count - 1]) continue;
    if (absent !== null) throw new BridgeCutError(`Session boundary ${absent} is absent from the transcript`);
    const end = resolveCut(records, primaryChain, lastKept);
    if (firstLater[count] <= end) throw new BridgeCutError("Session cut includes later pi content");
  }
}

/** Collects the uuids on the chain from the last chain record back to its root, as the bridge walks it. */
function findPrimaryChain(records: TranscriptRecord[], chain: Map<string, TranscriptRecord>): Set<string> {
  const path = new Set<string>();
  let leaf = records.findLast(isChainRecord);
  while (leaf !== undefined) {
    if (path.has(leaf.uuid)) throw new BridgeCutError(`Cycle in session parent chain at ${leaf.uuid}`);
    path.add(leaf.uuid);
    leaf = leaf.parentUuid ? chain.get(leaf.parentUuid) : undefined;
  }
  return path;
}

/** Returns the last record index a cut after the record at `index` keeps, or throws when that record is off the primary chain. */
function resolveCut(records: TranscriptRecord[], primaryChain: Set<string>, index: number): number {
  const uuid = records[index].uuid;
  if (uuid === undefined) throw new BridgeCutError("Cannot resolve a null or empty session boundary");
  // The bridge looks the boundary up again by its uuid, which may find an earlier record.
  const start = findBoundary(records, uuid);
  let resolved = records[start].uuid;
  const onPrimaryChain = resolved !== undefined && primaryChain.has(resolved);
  if (!onPrimaryChain) throw new BridgeCutError(`Cut boundary ${resolved} is not on the primary parent chain`);
  let end = start;
  for (let i = start + 1; i < records.length; i++) {
    const record = records[i];
    if (startsNextMessage(record)) break;
    const extendsCut = isChainRecord(record) && primaryChain.has(record.uuid) && record.parentUuid === resolved;
    if (extendsCut) {
      resolved = record.uuid;
      end = i;
    }
  }
  return end;
}

/** Says whether a record starts the next message, where a cut stops taking the records that follow its boundary. */
function startsNextMessage(record: TranscriptRecord): boolean {
  return record.type === "user" || record.type === "assistant" || record.queued;
}

/**
 * Finds a slot's record, or -1. Claude Code may save a reply of several
 * blocks as one record, and the bridge then names block N by the record's
 * uuid with its last 12 hex digits set to N.
 */
function findBoundary(records: TranscriptRecord[], uuid: string): number {
  const exact = records.findIndex((record) => record.uuid === uuid || record.queuedSource === uuid);
  if (exact >= 0) return exact;
  const block = Number.parseInt(uuid.slice(24), 16);
  return records.findIndex((record) => record.uuid?.startsWith(uuid.slice(0, 24)) && record.blockCount > block);
}

/** Reads each JSONL line into the fields the cut reads, without the audit records and lines that do not parse. */
function readRecords(jsonl: string): TranscriptRecord[] {
  const records: TranscriptRecord[] = [];
  for (const line of jsonl.split("\n")) {
    const record = toTranscriptRecord(parseObject(line));
    if (record !== null) records.push(record);
  }
  return records;
}

/** Picks the fields the cut reads from one parsed line, or returns null for an audit record or a line that is not one. */
function toTranscriptRecord(value: Record<string, unknown> | null): TranscriptRecord | null {
  if (value === null) return null;
  const type = value.type;
  if (typeof type !== "string") return null;
  if (AUDIT_TYPES.has(type)) return null;
  const attachment = asObject(value.attachment);
  const content = asObject(value.message)?.content;
  return {
    type,
    uuid: typeof value.uuid === "string" ? value.uuid : undefined,
    parentUuid: readParentUuid(value.parentUuid),
    queued: attachment?.type === "queued_command",
    queuedSource: readQueuedSource(type, attachment),
    blockCount: Array.isArray(content) ? content.length : 0,
  };
}

/** Reads a record's `parentUuid`, which is null on the chain's root, or undefined when it is neither a string nor null. */
function readParentUuid(value: unknown): string | null | undefined {
  if (value === null) return null;
  return typeof value === "string" ? value : undefined;
}

/** Reads the queued message's uuid from a `queued_command` attachment record, or undefined. */
function readQueuedSource(type: string, attachment: Record<string, unknown> | null): string | undefined {
  if (type !== "attachment") return undefined;
  if (attachment?.type !== "queued_command") return undefined;
  const source = attachment.source_uuid;
  return typeof source === "string" ? source : undefined;
}

/** Says whether a record sits on the parent chain, with a uuid and a string or null parent. */
function isChainRecord(record: TranscriptRecord): record is TranscriptRecord & { uuid: string } {
  return CHAIN_TYPES.has(record.type) && record.uuid !== undefined && record.parentUuid !== undefined;
}

/** Parses a JSON object, or returns null for anything else. */
export function parseObject(text: string): Record<string, unknown> | null {
  try {
    return asObject(JSON.parse(text));
  } catch {
    return null;
  }
}

/** Returns a value as an object, or null when it is not one. */
function asObject(value: unknown): Record<string, unknown> | null {
  const isObject = typeof value === "object" && value !== null && !Array.isArray(value);
  return isObject ? (value as Record<string, unknown>) : null;
}
