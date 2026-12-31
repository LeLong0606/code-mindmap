import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';

const ROOT = path.resolve(import.meta.dirname, '..');

function collectTsFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectTsFiles(fullPath));
    } else if (entry.isFile() && (entry.name.endsWith('.ts') || entry.name.endsWith('.tsx'))) {
      results.push(fullPath);
    }
  }
  return results;
}

test('P2 free-tier contract: LicenseModal.tsx and license/mod.rs are deleted', () => {
  assert.equal(
    fs.existsSync(path.join(ROOT, 'src/components/LicenseModal.tsx')),
    false,
    'src/components/LicenseModal.tsx must be deleted',
  );
  assert.equal(
    fs.existsSync(path.join(ROOT, 'src-tauri/src/license/mod.rs')),
    false,
    'src-tauri/src/license/mod.rs must be deleted',
  );
});

test('P2 free-tier contract: Cargo.toml does not depend on ed25519-dalek or base64', () => {
  const cargoToml = fs.readFileSync(path.join(ROOT, 'src-tauri/Cargo.toml'), 'utf8');
  assert.equal(
    cargoToml.includes('ed25519-dalek'),
    false,
    'src-tauri/Cargo.toml must not contain ed25519-dalek',
  );
  assert.equal(
    cargoToml.includes('base64'),
    false,
    'src-tauri/Cargo.toml must not contain base64',
  );
});

test('P2 free-tier contract: src/ contains no license command or LicenseModal references', () => {
  const forbidden = ['get_license_status_cmd', 'activate_license_key_cmd', 'LicenseModal'];
  const tsFiles = collectTsFiles(path.join(ROOT, 'src'));
  assert.ok(tsFiles.length > 0, 'Expected TypeScript files under src/');

  for (const filePath of tsFiles) {
    const content = fs.readFileSync(filePath, 'utf8');
    const rel = path.relative(ROOT, filePath).replace(/\\/g, '/');
    for (const token of forbidden) {
      assert.equal(
        content.includes(token),
        false,
        `${rel} must not contain "${token}"`,
      );
    }
  }
});
