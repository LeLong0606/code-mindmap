import type { LiveEventWithId, LiveFileEvent, TrailStep } from '../types.ts';
import { pruneExpiredPulseTs } from './canvasStateHelpers.ts';
import {
  LIVE_PULSE_TTL_MS,
  liveEventToLogEntry,
  type FlowLogEntry,
} from './neuralFlowEngine.ts';

/**
 * Fixed-capacity circular buffer with O(1) push/overwrite and O(1) clear.
 */
export class RingBuffer<T> {
  readonly capacity: number;
  private readonly buffer: Array<T | undefined>;
  private head = 0;
  private count = 0;

  constructor(capacity: number) {
    if (!Number.isInteger(capacity) || capacity < 1) {
      throw new RangeError('RingBuffer capacity must be a positive integer');
    }
    this.capacity = capacity;
    this.buffer = new Array<T | undefined>(capacity);
  }

  get size(): number {
    return this.count;
  }

  push(item: T): void {
    if (this.count < this.capacity) {
      const writeIdx = (this.head + this.count) % this.capacity;
      this.buffer[writeIdx] = item;
      this.count += 1;
      return;
    }
    this.buffer[this.head] = item;
    this.head = (this.head + 1) % this.capacity;
  }

  pushMany(items: readonly T[]): void {
    for (let i = 0; i < items.length; i += 1) {
      this.push(items[i]);
    }
  }

  peekLast(): T | undefined {
    if (this.count === 0) return undefined;
    return this.buffer[(this.head + this.count - 1) % this.capacity];
  }

  toArray(): T[] {
    const out = new Array<T>(this.count);
    for (let i = 0; i < this.count; i += 1) {
      out[i] = this.buffer[(this.head + i) % this.capacity] as T;
    }
    return out;
  }

  clear(): void {
    this.buffer.fill(undefined);
    this.head = 0;
    this.count = 0;
  }
}

export type LivePulseRecord = Record<number, { action: string; provider?: string | null }>;
export type FlowPulseTsRecord = Record<number, number>;

export type AcceptedBatchEvent = {
  fileId: number;
  event: LiveFileEvent;
  pulseTs: number;
  trailSeq: number;
  isDuplicateTrail: boolean;
  prevTrailStep: TrailStep | undefined;
};

export type CoalesceLiveEventBatchInput = {
  events: readonly LiveEventWithId[];
  flowLogsRing: RingBuffer<FlowLogEntry>;
  trailRing: RingBuffer<TrailStep>;
  prevLivePulses: Readonly<LivePulseRecord>;
  prevFlowPulseTs: Readonly<FlowPulseTsRecord>;
  nextSeq: number;
  nowMs?: number;
  pulseTtlMs?: number;
};

export type CoalesceLiveEventBatchResult = {
  livePulses: LivePulseRecord;
  flowPulseTs: FlowPulseTsRecord;
  flowLogs: FlowLogEntry[];
  trail: TrailStep[];
  activeTrailIdx: number | null;
  trailChanged: boolean;
  nextSeq: number;
  acceptedEvents: AcceptedBatchEvent[];
  touchedFileIds: number[];
  lastFileId: number | null;
};

let batchLogSeqCounter = 0;

export function createFlowLogEntry(entry: Omit<FlowLogEntry, 'id'>): FlowLogEntry {
  batchLogSeqCounter += 1;
  return {
    ...entry,
    id: `flog-${entry.ts}-${batchLogSeqCounter}`,
  };
}

/**
 * Coalesces a batch of live file events into updated pulse maps, bounded log/trail
 * ring buffers, and ordered metadata in a single pass for one React commit.
 */
export function coalesceLiveEventBatch({
  events,
  flowLogsRing,
  trailRing,
  prevLivePulses,
  prevFlowPulseTs,
  nextSeq,
  nowMs,
  pulseTtlMs = LIVE_PULSE_TTL_MS,
}: CoalesceLiveEventBatchInput): CoalesceLiveEventBatchResult {
  const referenceNow = nowMs ?? Date.now();

  const flowPulseTs = pruneExpiredPulseTs(prevFlowPulseTs, referenceNow, pulseTtlMs);
  const livePulses: LivePulseRecord = {};
  for (const key of Object.keys(flowPulseTs)) {
    const id = Number(key);
    const existing = prevLivePulses[id];
    if (existing) {
      livePulses[id] = existing;
    }
  }

  const acceptedEvents: AcceptedBatchEvent[] = [];
  const touchedSet = new Set<number>();
  let currentSeq = nextSeq;
  let trailChanged = false;
  let lastFileId: number | null = null;

  for (let i = 0; i < events.length; i += 1) {
    const item = events[i];
    if (item.fileId === null) continue;

    const fileId = item.fileId;
    const rawTs = item.event.ts;
    const pulseTs = Number.isFinite(rawTs) && rawTs > 0 ? Math.min(rawTs, referenceNow) : referenceNow;
    livePulses[fileId] = {
      action: item.event.action,
      provider: item.event.provider,
    };
    flowPulseTs[fileId] = pulseTs;

    flowLogsRing.push(createFlowLogEntry(liveEventToLogEntry(item, pulseTs)));

    const prevTrailStep = trailRing.peekLast();
    const isDuplicateTrail =
      Boolean(prevTrailStep) &&
      prevTrailStep!.fileId === fileId &&
      prevTrailStep!.action === item.event.action;

    let trailSeq = prevTrailStep?.seq ?? 0;
    if (!isDuplicateTrail) {
      trailSeq = currentSeq;
      currentSeq += 1;
      trailRing.push({
        seq: trailSeq,
        fileId,
        relPath: item.event.relPath,
        action: item.event.action,
        provider: item.event.provider,
      });
      trailChanged = true;
    }

    acceptedEvents.push({
      fileId,
      event: item.event,
      pulseTs,
      trailSeq,
      isDuplicateTrail,
      prevTrailStep,
    });
    touchedSet.add(fileId);
    lastFileId = fileId;
  }

  const flowLogs = flowLogsRing.toArray();
  const trail = trailRing.toArray();
  const activeTrailIdx = trail.length > 0 ? trail.length - 1 : null;

  return {
    livePulses,
    flowPulseTs,
    flowLogs,
    trail,
    activeTrailIdx,
    trailChanged,
    nextSeq: currentSeq,
    acceptedEvents,
    touchedFileIds: Array.from(touchedSet),
    lastFileId,
  };
}
