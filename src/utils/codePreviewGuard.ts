export const MAX_SHIKI_CHARS = 256_000;
export const MAX_SHIKI_LINE_LENGTH = 2_000;

/**
 * Skips expensive Shiki tokenization on large (>256 KB) or minified (single line >2,000 chars) source.
 */
export function shouldHighlightWithShiki(source: string): boolean {
  if (source.length > MAX_SHIKI_CHARS) {
    return false;
  }

  let lineStart = 0;
  for (let i = 0; i <= source.length; i += 1) {
    if (i === source.length || source.charCodeAt(i) === 10) {
      const lineEnd = i > lineStart && source.charCodeAt(i - 1) === 13 ? i - 1 : i;
      if (lineEnd - lineStart > MAX_SHIKI_LINE_LENGTH) {
        return false;
      }
      lineStart = i + 1;
    }
  }

  return true;
}
