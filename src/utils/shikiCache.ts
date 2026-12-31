export const DEFAULT_SHIKI_CACHE_MAX_BYTES = 16 * 1024 * 1024;

function fnv1aDigest(text: string): string {
  let h1 = 0x811c9dc5;
  let h2 = 0x811c9dc5;
  for (let i = 0; i < text.length; i += 1) {
    const code = text.charCodeAt(i);
    h1 ^= code;
    h1 = Math.imul(h1, 0x01000193);
    h2 ^= code ^ (i & 0xff);
    h2 = Math.imul(h2, 0x01000193);
  }
  return `${(h1 >>> 0).toString(16).padStart(8, '0')}${(h2 >>> 0).toString(16).padStart(8, '0')}`;
}

export function buildShikiCacheKey(
  workspaceKey: string,
  relPath: string,
  content: string,
  themeMode: 'dark' | 'light',
  visibleCount: number,
): string {
  const digest = fnv1aDigest(content);
  return `${workspaceKey}\0${relPath}\0${themeMode}\0${visibleCount}\0${content.length}:${digest}`;
}

type CacheEntry = {
  html: string;
  bytes: number;
};

export class ShikiHtmlCache {
  private readonly maxBytes: number;
  private readonly entries = new Map<string, CacheEntry>();
  private totalBytes = 0;

  constructor(maxBytes = DEFAULT_SHIKI_CACHE_MAX_BYTES) {
    this.maxBytes = Math.max(0, maxBytes);
  }

  get size(): number {
    return this.entries.size;
  }

  get currentBytes(): number {
    return this.totalBytes;
  }

  get(key: string): string | undefined {
    const existing = this.entries.get(key);
    if (!existing) return undefined;
    // Refresh insertion order for LRU eviction.
    this.entries.delete(key);
    this.entries.set(key, existing);
    return existing.html;
  }

  set(key: string, html: string): void {
    const bytes = html.length * 2;
    const previous = this.entries.get(key);
    if (previous) {
      this.totalBytes -= previous.bytes;
      this.entries.delete(key);
    }

    if (bytes > this.maxBytes) {
      return;
    }

    while (this.totalBytes + bytes > this.maxBytes && this.entries.size > 0) {
      const oldestKey = this.entries.keys().next().value;
      if (oldestKey === undefined) break;
      const oldest = this.entries.get(oldestKey);
      this.entries.delete(oldestKey);
      if (oldest) {
        this.totalBytes -= oldest.bytes;
      }
    }

    this.entries.set(key, { html, bytes });
    this.totalBytes += bytes;
  }

  clear(): void {
    this.entries.clear();
    this.totalBytes = 0;
  }
}

export const shikiHtmlCache = new ShikiHtmlCache();

export function clearShikiCache(): void {
  shikiHtmlCache.clear();
}
