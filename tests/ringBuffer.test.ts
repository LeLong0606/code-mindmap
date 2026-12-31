import assert from 'node:assert/strict';
import { test } from 'node:test';
import { RingBuffer, coalesceLiveEventBatch } from '../src/utils/ringBuffer.ts';
import type { FlowLogEntry } from '../src/utils/neuralFlowEngine.ts';
import type { TrailStep } from '../src/types.ts';

test('p4_ring_buffer_overwrites_oldest_in_o1_and_respects_capacity', () => {
  const rb = new RingBuffer<number>(4);

  assert.equal(rb.capacity, 4);
  assert.equal(rb.size, 0);
  assert.deepEqual(rb.toArray(), []);

  // Push within capacity
  rb.push(10);
  rb.push(20);
  rb.push(30);
  assert.equal(rb.size, 3);
  assert.deepEqual(rb.toArray(), [10, 20, 30]);

  // Fill to exact capacity
  rb.push(40);
  assert.equal(rb.size, 4);
  assert.deepEqual(rb.toArray(), [10, 20, 30, 40]);

  // Overflow: oldest items overwritten in O(1), maintaining oldest -> newest order
  rb.push(50);
  rb.push(60);
  assert.equal(rb.size, 4);
  assert.deepEqual(rb.toArray(), [30, 40, 50, 60]);

  // pushMany with wrap-around > capacity
  rb.pushMany([70, 80, 90, 100, 110]);
  assert.equal(rb.size, 4);
  assert.deepEqual(rb.toArray(), [80, 90, 100, 110]);

  // clear resets size & contents, and buffer remains reusable
  rb.clear();
  assert.equal(rb.size, 0);
  assert.deepEqual(rb.toArray(), []);

  rb.push(1);
  rb.push(2);
  assert.equal(rb.size, 2);
  assert.deepEqual(rb.toArray(), [1, 2]);
});

test('l12_coalesce_live_event_batch_clamps_future_timestamps_and_uses_wall_clock_default', () => {
  const flowLogsRing = new RingBuffer<FlowLogEntry>(16);
  const trailRing = new RingBuffer<TrailStep>(16);
  const now = Date.now();
  const futureSkewTs = now + 120_000;
  const recentPulseTs = now - 500;

  // Without explicit nowMs, a future-skewed event must NOT advance referenceNow and prune recent pulses
  const resDefaultNow = coalesceLiveEventBatch({
    events: [
      {
        fileId: 42,
        event: {
          relPath: 'src/future.ts',
          action: 'edit',
          provider: 'claude-code',
          ts: futureSkewTs,
        },
      },
    ],
    flowLogsRing,
    trailRing,
    prevLivePulses: {
      7: { action: 'read', provider: 'codex' },
    },
    prevFlowPulseTs: {
      7: recentPulseTs,
    },
    nextSeq: 1,
    pulseTtlMs: 2800,
  });

  assert.equal(resDefaultNow.livePulses[7]?.action, 'read');
  assert.equal(resDefaultNow.flowPulseTs[7], recentPulseTs);
  assert.ok(resDefaultNow.flowPulseTs[42] <= Date.now());
  assert.ok(resDefaultNow.flowPulseTs[42] >= now - 50);

  // With explicit nowMs, future event.ts is clamped strictly to nowMs
  const fixedNow = 1_700_000_000_000;
  const resFixedNow = coalesceLiveEventBatch({
    events: [
      {
        fileId: 10,
        event: {
          relPath: 'src/skewed.ts',
          action: 'create',
          provider: 'codex',
          ts: fixedNow + 60_000,
        },
      },
      {
        fileId: 11,
        event: {
          relPath: 'src/past.ts',
          action: 'edit',
          provider: 'codex',
          ts: fixedNow - 200,
        },
      },
    ],
    flowLogsRing: new RingBuffer<FlowLogEntry>(16),
    trailRing: new RingBuffer<TrailStep>(16),
    prevLivePulses: {
      9: { action: 'read', provider: 'codex' },
    },
    prevFlowPulseTs: {
      9: fixedNow - 1000,
    },
    nextSeq: 1,
    nowMs: fixedNow,
    pulseTtlMs: 2800,
  });

  assert.equal(resFixedNow.flowPulseTs[9], fixedNow - 1000);
  assert.equal(resFixedNow.flowPulseTs[10], fixedNow);
  assert.equal(resFixedNow.flowPulseTs[11], fixedNow - 200);
  assert.equal(resFixedNow.acceptedEvents[0].pulseTs, fixedNow);
  assert.equal(resFixedNow.acceptedEvents[1].pulseTs, fixedNow - 200);
});
