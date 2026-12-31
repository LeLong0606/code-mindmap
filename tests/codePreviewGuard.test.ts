import assert from 'node:assert/strict';
import { test } from 'node:test';
import { shouldHighlightWithShiki } from '../src/utils/codePreviewGuard.ts';

test('p5_skips_shiki_on_minified_single_line_or_over_256kb_content', () => {
  // Normal multi-line TypeScript source passes
  const normalSource = Array.from({ length: 100 }, (_, i) => `export const v${i} = ${i};`).join('\n');
  assert.equal(shouldHighlightWithShiki(normalSource), true);

  // Over 256 KB (> 256_000 chars) is skipped
  const over256Kb = 'const x = 1;\n'.repeat(25_000);
  assert.ok(over256Kb.length > 256_000);
  assert.equal(shouldHighlightWithShiki(over256Kb), false);

  // Minified single-line 50 KB JS bundle (> 2_000 chars on a line) is skipped
  const minifiedSingleLine = 'function a(){return 1;}'.repeat(2200);
  assert.ok(minifiedSingleLine.length > 40_000 && minifiedSingleLine.length < 256_000);
  assert.equal(shouldHighlightWithShiki(minifiedSingleLine), false);

  // Boundary: 2_000 chars on a single line passes; 2_001 fails
  assert.equal(shouldHighlightWithShiki('a'.repeat(2000)), true);
  assert.equal(shouldHighlightWithShiki('a'.repeat(2001)), false);
});
