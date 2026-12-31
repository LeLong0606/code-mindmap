import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';

const ROOT = path.resolve(import.meta.dirname, '..');

function readRepoFile(relPath: string): string {
  return fs.readFileSync(path.join(ROOT, relPath), 'utf8');
}

function extractRunBlocks(yamlText: string): string[] {
  const lines = yamlText.split(/\r?\n/);
  const blocks: string[] = [];

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    const match = line.match(/^(\s*)(?:-\s+)?run:\s*(.*)$/);
    if (!match) continue;

    const baseIndent = match[1].length + (line.trimStart().startsWith('- ') ? 2 : 0);
    const inlineValue = match[2].trim();

    if (inlineValue === '|' || inlineValue === '>' || inlineValue === '|-' || inlineValue === '>-') {
      const collected: string[] = [];
      let j = i + 1;
      while (j < lines.length) {
        const nextLine = lines[j];
        if (nextLine.trim() === '') {
          collected.push(nextLine);
          j += 1;
          continue;
        }
        const nextIndent = nextLine.match(/^(\s*)/)?.[1].length ?? 0;
        if (nextIndent <= baseIndent) break;
        collected.push(nextLine);
        j += 1;
      }
      blocks.push(collected.join('\n'));
      i = j - 1;
    } else {
      blocks.push(inlineValue);
    }
  }

  return blocks;
}

function extractTopLevelPermissions(yamlText: string): string {
  const lines = yamlText.split(/\r?\n/);
  const idx = lines.findIndex((line) => /^permissions:\s*/.test(line));
  if (idx === -1) return '';

  const collected = [lines[idx]];
  for (let i = idx + 1; i < lines.length; i += 1) {
    const line = lines[i];
    if (line.trim() === '' || line.trimStart().startsWith('#')) continue;
    if (!/^\s+/.test(line)) break;
    collected.push(line);
  }
  return collected.join('\n');
}

function splitWorkflowJobs(yamlText: string): Map<string, string> {
  const lines = yamlText.split(/\r?\n/);
  const jobsIdx = lines.findIndex((line) => /^jobs:\s*$/.test(line));
  const jobs = new Map<string, string>();
  if (jobsIdx === -1) return jobs;

  let currentJobName: string | null = null;
  let currentLines: string[] = [];

  for (let i = jobsIdx + 1; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^\S/.test(line) && !line.startsWith('#')) break;
    const jobMatch = line.match(/^  ([A-Za-z0-9_-]+):\s*$/);
    if (jobMatch) {
      if (currentJobName !== null) {
        jobs.set(currentJobName, currentLines.join('\n'));
      }
      currentJobName = jobMatch[1];
      currentLines = [line];
    } else if (currentJobName !== null) {
      currentLines.push(line);
    }
  }

  if (currentJobName !== null) {
    jobs.set(currentJobName, currentLines.join('\n'));
  }
  return jobs;
}

function extractUsesTargets(yamlText: string): string[] {
  const matches = [...yamlText.matchAll(/^\s*(?:-\s+)?uses:\s*([^\s#]+)/gm)];
  return matches.map((m) => m[1]);
}

function extractCheckoutBlocks(yamlText: string): string[] {
  const lines = yamlText.split(/\r?\n/);
  const blocks: string[] = [];

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (!/uses:\s*actions\/checkout@/.test(line)) continue;
    const stepIndent = line.match(/^(\s*)/)?.[1].length ?? 0;
    const blockLines = [line];
    for (let j = i + 1; j < lines.length; j += 1) {
      const next = lines[j];
      if (next.trim() === '') continue;
      if (/^\s*-\s+/.test(next) && (next.match(/^(\s*)/)?.[1].length ?? 0) <= stepIndent) break;
      const nextIndent = next.match(/^(\s*)/)?.[1].length ?? 0;
      if (nextIndent < stepIndent) break;
      blockLines.push(next);
    }
    blocks.push(blockLines.join('\n'));
  }

  return blocks;
}

test('tauri.conf.json defines a non-empty CSP without unsafe-eval', () => {
  const conf = JSON.parse(readRepoFile('src-tauri/tauri.conf.json')) as {
    app?: { security?: { csp?: unknown } };
  };
  const csp = conf.app?.security?.csp;
  assert.equal(typeof csp, 'string', 'app.security.csp must be a string');
  assert.ok((csp as string).trim().length > 0, 'app.security.csp must be non-empty');
  assert.equal((csp as string).includes("'unsafe-eval'"), false, "CSP must not contain 'unsafe-eval'");
});

test('capabilities/default.json scopes process plugin to process:allow-restart only', () => {
  const cap = JSON.parse(readRepoFile('src-tauri/capabilities/default.json')) as {
    permissions?: unknown[];
  };
  const permissions = cap.permissions ?? [];
  assert.equal(permissions.includes('process:default'), false, 'must not grant process:default');
  assert.equal(permissions.includes('process:allow-restart'), true, 'must grant process:allow-restart');
});

for (const wfPath of ['.github/workflows/ci.yml', '.github/workflows/release.yml']) {
  test(`${wfPath} pins all actions to 40-char SHAs, uses top-level contents: read, and avoids ref_name in run blocks`, () => {
    const content = readRepoFile(wfPath);

    const runBlocks = extractRunBlocks(content);
    for (const block of runBlocks) {
      assert.equal(
        block.includes('${{ github.ref_name }}'),
        false,
        `${wfPath} must not interpolate \${{ github.ref_name }} inside run: blocks`,
      );
    }

    const usesTargets = extractUsesTargets(content);
    assert.ok(usesTargets.length > 0, `${wfPath} should have uses: steps`);
    for (const target of usesTargets) {
      assert.match(
        target,
        /@[0-9a-f]{40}$/,
        `${wfPath} action "${target}" must be pinned to a 40-char lowercase hex commit SHA`,
      );
    }

    const topPerms = extractTopLevelPermissions(content);
    assert.match(topPerms, /contents:\s*read/, `${wfPath} top-level permissions must be contents: read`);
    assert.doesNotMatch(topPerms, /contents:\s*write/, `${wfPath} must not grant workflow-wide contents: write`);
  });
}

test('release.yml sets persist-credentials: false on checkout and runs npm test + cargo test in Windows and macOS jobs', () => {
  const releaseYml = readRepoFile('.github/workflows/release.yml');

  const checkouts = extractCheckoutBlocks(releaseYml);
  assert.ok(checkouts.length >= 2, 'release.yml must have checkout steps for Windows and macOS');
  for (const block of checkouts) {
    assert.match(
      block,
      /persist-credentials:\s*false/,
      'every actions/checkout step in release.yml must set persist-credentials: false',
    );
  }

  const jobs = splitWorkflowJobs(releaseYml);
  for (const jobName of ['release-windows', 'release-macos']) {
    const jobText = jobs.get(jobName);
    assert.ok(jobText, `release.yml must define ${jobName}`);
    const runText = extractRunBlocks(jobText).join('\n');
    assert.match(runText, /\bnpm test\b/, `${jobName} must run npm test`);
    assert.match(runText, /\bcargo test\b/, `${jobName} must run cargo test`);
  }
});

test('tools/roslyn-graph/roslyn-graph.csproj enables NuGet lock file verification', () => {
  const csproj = readRepoFile('tools/roslyn-graph/roslyn-graph.csproj');
  assert.ok(
    csproj.includes('<RestorePackagesWithLockFile>true</RestorePackagesWithLockFile>'),
    'roslyn-graph.csproj must contain <RestorePackagesWithLockFile>true</RestorePackagesWithLockFile>',
  );
});

test('package.json, src-tauri/Cargo.toml, and src-tauri/tauri.conf.json declare matching versions', () => {
  const pkg = JSON.parse(readRepoFile('package.json')) as { version?: unknown };
  const tauriConf = JSON.parse(readRepoFile('src-tauri/tauri.conf.json')) as { version?: unknown };
  const cargoToml = readRepoFile('src-tauri/Cargo.toml');
  const cargoVersionMatch = cargoToml.match(/\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m);

  assert.equal(typeof pkg.version, 'string', 'package.json version must be a string');
  assert.equal(typeof tauriConf.version, 'string', 'tauri.conf.json version must be a string');
  assert.ok(cargoVersionMatch, 'src-tauri/Cargo.toml [package] must declare version');

  const cargoVersion = cargoVersionMatch[1];
  assert.match(pkg.version as string, /^\d+\.\d+\.\d+/, 'package.json version must be semver');
  assert.equal(tauriConf.version, pkg.version, 'tauri.conf.json version must match package.json');
  assert.equal(cargoVersion, pkg.version, 'Cargo.toml version must match package.json');
});

test('tauri.conf.json bundle.targets is not restricted to Windows-only targets', () => {
  const tauriConf = JSON.parse(readRepoFile('src-tauri/tauri.conf.json')) as {
    bundle?: { targets?: unknown };
  };
  const targets = tauriConf.bundle?.targets;
  const windowsOnly = new Set(['nsis', 'msi']);

  if (typeof targets === 'string') {
    assert.equal(targets, 'all', 'string bundle.targets must be "all"');
  } else {
    assert.ok(Array.isArray(targets) && targets.length > 0, 'bundle.targets must be "all" or a non-empty array');
    assert.ok(
      targets.some((target) => !windowsOnly.has(String(target))),
      'bundle.targets must not be restricted to Windows-only targets',
    );
  }
});

test('release.yml includes --bundles app,dmg in release-macos and ci.yml includes a macos-latest check job', () => {
  const releaseYml = readRepoFile('.github/workflows/release.yml');
  const releaseJobs = splitWorkflowJobs(releaseYml);
  const macosReleaseJob = releaseJobs.get('release-macos');
  assert.ok(macosReleaseJob, 'release.yml must define release-macos');
  assert.match(
    macosReleaseJob,
    /--bundles\s+app,dmg\b/,
    'release-macos must pass --bundles app,dmg to tauri-action',
  );

  const ciYml = readRepoFile('.github/workflows/ci.yml');
  const ciJobs = splitWorkflowJobs(ciYml);
  const hasMacosCheck = [...ciJobs.values()].some(
    (jobText) => /runs-on:\s*macos-latest\b/.test(jobText) && /\bcargo check\b/.test(jobText),
  );
  assert.equal(hasMacosCheck, true, 'ci.yml must include a macos-latest job running cargo check');
});
