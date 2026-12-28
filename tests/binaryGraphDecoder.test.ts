import assert from 'node:assert/strict';
import { test } from 'node:test';
import { decodeBinaryGraph, dsmHitTestCell } from '../src/utils/binaryGraphDecoder.ts';

function buildSampleBuffer(): ArrayBuffer {
  const buf = new ArrayBuffer(16 + 2 * 24 + 1 * 16);
  const view = new DataView(buf);
  // Magic "CMG1"
  view.setUint8(0, 'C'.charCodeAt(0));
  view.setUint8(1, 'M'.charCodeAt(0));
  view.setUint8(2, 'G'.charCodeAt(0));
  view.setUint8(3, '1'.charCodeAt(0));
  view.setUint32(4, 2, true);
  view.setUint32(8, 1, true);
  view.setUint32(12, 0, true);

  // Node 0 at offset 16
  view.setUint32(16, 10, true);
  view.setFloat32(20, 12.5, true);
  view.setFloat32(24, -40.25, true);
  view.setFloat32(28, 220, true);
  view.setFloat32(32, 64, true);
  view.setUint32(36, 1, true);

  // Node 1 at offset 40
  view.setUint32(40, 20, true);
  view.setFloat32(44, 340, true);
  view.setFloat32(48, 80, true);
  view.setFloat32(52, 220, true);
  view.setFloat32(56, 64, true);
  view.setUint32(60, 0, true);

  // Edge 0 at offset 64
  view.setUint32(64, 10, true);
  view.setUint32(68, 20, true);
  view.setUint32(72, 15, true);
  view.setUint32(76, 1, true);
  return buf;
}

test('P2-T1: decodeBinaryGraph parses CMG1 TypedArrays and rejects corrupt buffers', () => {
  const buf = buildSampleBuffer();
  const decoded = decodeBinaryGraph(buf);
  assert.equal(decoded.nodeCount, 2);
  assert.equal(decoded.edgeCount, 1);
  assert.equal(decoded.nodes[0].id, 10);
  assert.equal(decoded.nodes[0].x, 12.5);
  assert.equal(decoded.nodes[0].y, -40.25);
  assert.equal(decoded.edges[0].weight, 15);
  assert.equal(decoded.nodeCoords[0], 12.5);

  const badMagic = buf.slice(0);
  new Uint8Array(badMagic)[0] = 'X'.charCodeAt(0);
  assert.throws(() => decodeBinaryGraph(badMagic), /Invalid binary graph magic/);

  assert.throws(() => decodeBinaryGraph(buf.slice(0, 20)), /mismatch/);
});

test('P2-T2: dsmHitTestCell maps coordinates accurately and handles boundaries', () => {
  assert.deepEqual(dsmHitTestCell(185, 205, 20, 140, 10), [3, 2]);
  assert.equal(dsmHitTestCell(100, 100, 20, 140, 10), null);
  assert.equal(dsmHitTestCell(350, 200, 20, 140, 10), null);
});
