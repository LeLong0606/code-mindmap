import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  buildShikiCacheKey,
  DEFAULT_SHIKI_CACHE_MAX_BYTES,
  ShikiHtmlCache,
} from '../src/utils/shikiCache.ts';

test('P2-REL-01: buildShikiCacheKey isolates identical relPath/visibleCount across workspaces', () => {
  const content = 'export const answer = 42;\n';
  const keyA = buildShikiCacheKey('D:\\repo-alpha', 'src/index.ts', content, 'dark', 1200);
  const keyB = buildShikiCacheKey('D:\\repo-beta', 'src/index.ts', content, 'dark', 1200);

  assert.notEqual(keyA, keyB);
});

test('P2-REL-01: buildShikiCacheKey changes when content is edited with same relPath and line count', () => {
  const key1 = buildShikiCacheKey('D:\\repo-alpha', 'src/index.ts', 'const a = 1;\n', 'dark', 1200);
  const key2 = buildShikiCacheKey('D:\\repo-alpha', 'src/index.ts', 'const a = 2;\n', 'dark', 1200);

  assert.notEqual(key1, key2);
});

test('P2-REL-01: ShikiHtmlCache defaults to 16 MB, evicts LRU entries on budget overflow, and supports clear()', () => {
  assert.equal(DEFAULT_SHIKI_CACHE_MAX_BYTES, 16 * 1024 * 1024);

  // Each UTF-16 char is 2 bytes, so a 10-char string is 20 bytes.
  const cache = new ShikiHtmlCache(50);
  cache.set('k1', 'a'.repeat(10)); // 20 bytes
  cache.set('k2', 'b'.repeat(10)); // 40 bytes total

  // Access k1 so k2 becomes the least recently used entry.
  assert.equal(cache.get('k1'), 'a'.repeat(10));

  // Adding 20 more bytes exceeds 50-byte cap -> k2 should be evicted, k1 retained.
  cache.set('k3', 'c'.repeat(10));
  assert.equal(cache.get('k2'), undefined);
  assert.equal(cache.get('k1'), 'a'.repeat(10));
  assert.equal(cache.get('k3'), 'c'.repeat(10));
  assert.ok(cache.currentBytes <= 50);

  cache.clear();
  assert.equal(cache.size, 0);
  assert.equal(cache.currentBytes, 0);
  assert.equal(cache.get('k1'), undefined);
});
