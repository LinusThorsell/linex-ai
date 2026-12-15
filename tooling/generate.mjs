import { spawnSync } from 'node:child_process';
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { createClient } from '@hey-api/openapi-ts';

import { managerClientConfig } from '../manager-ui/openapi-ts.config.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const checkedOpenApi = join(root, 'openapi/manager-v1.json');
const checkedClient = join(root, 'manager-ui/src/lib/api/generated');
const mode = process.argv[2];

export function spawnFailureDetail(result) {
  const stderr = typeof result.stderr === 'string' ? result.stderr.trim() : '';
  return stderr || result.error?.message || 'unknown error';
}

function generateOpenApi(path) {
  const result = spawnSync(
    'cargo',
    ['run', '--quiet', '--locked', '-p', 'linex-manager', '--', 'openapi'],
    { cwd: root, encoding: 'utf8', maxBuffer: 4 * 1024 * 1024 },
  );
  if (result.status !== 0) {
    throw new Error(`Rust OpenAPI generation failed: ${spawnFailureDetail(result)}`);
  }
  if (!result.stdout.endsWith('\n')) {
    throw new Error('Rust OpenAPI output must have one terminal newline');
  }
  writeFileSync(path, result.stdout, 'utf8');
}

async function generateTree(directory) {
  mkdirSync(directory, { recursive: true });
  const openApi = join(directory, 'manager-v1.json');
  const client = join(directory, 'client');
  generateOpenApi(openApi);
  await createClient(managerClientConfig(openApi, client));
  const formatted = spawnSync(
    'corepack',
    [
      'pnpm',
      'exec',
      'prettier',
      '--write',
      '--ignore-unknown',
      '--config',
      join(root, 'prettier.config.mjs'),
      client,
    ],
    { cwd: root, encoding: 'utf8' },
  );
  if (formatted.status !== 0) {
    throw new Error(`Pinned TypeScript formatting failed: ${spawnFailureDetail(formatted)}`);
  }
  return { client, openApi };
}

function entries(path) {
  if (!existsSync(path)) return [];
  if (!statSync(path).isDirectory()) return [basename(path)];
  return readdirSync(path, { withFileTypes: true })
    .flatMap((entry) => {
      const child = join(path, entry.name);
      return entry.isDirectory()
        ? entries(child).map((nested) => join(entry.name, nested))
        : [entry.name];
    })
    .sort();
}

export function assertByteIdentical(left, right, label) {
  if (!existsSync(left) || !existsSync(right)) {
    throw new Error(`${label} is missing; run make generate`);
  }
  const leftStat = statSync(left);
  const rightStat = statSync(right);
  if (leftStat.isDirectory() !== rightStat.isDirectory()) {
    throw new Error(`${label} has a file/directory shape mismatch`);
  }
  if (leftStat.isDirectory()) {
    const leftEntries = entries(left);
    const rightEntries = entries(right);
    if (JSON.stringify(leftEntries) !== JSON.stringify(rightEntries)) {
      throw new Error(`${label} file list drifted; run make generate`);
    }
    for (const path of leftEntries) {
      assertByteIdentical(join(left, path), join(right, path), `${label}/${path}`);
    }
    return;
  }
  if (!readFileSync(left).equals(readFileSync(right))) {
    throw new Error(`${label} differs byte-for-byte; run make generate`);
  }
}

async function main() {
  if (!['--check', '--write'].includes(mode)) {
    throw new Error('usage: node tooling/generate.mjs --check|--write');
  }
  const temporaryRoot = mkdtempSync(join(tmpdir(), 'linex-generate-'));
  try {
    const first = await generateTree(join(temporaryRoot, 'first'));
    const second = await generateTree(join(temporaryRoot, 'second'));
    assertByteIdentical(first.openApi, second.openApi, 'OpenAPI repeat generation');
    assertByteIdentical(first.client, second.client, 'TypeScript client repeat generation');

    if (mode === '--check') {
      assertByteIdentical(first.openApi, checkedOpenApi, relative(root, checkedOpenApi));
      assertByteIdentical(first.client, checkedClient, relative(root, checkedClient));
      console.log('Generated OpenAPI and TypeScript client are deterministic and current.');
    } else {
      mkdirSync(dirname(checkedOpenApi), { recursive: true });
      writeFileSync(checkedOpenApi, readFileSync(first.openApi));
      rmSync(resolve(checkedClient), { force: true, recursive: true });
      mkdirSync(dirname(checkedClient), { recursive: true });
      cpSync(first.client, checkedClient, { recursive: true });
      console.log('Generated OpenAPI and TypeScript client updated deterministically.');
    }
  } finally {
    rmSync(temporaryRoot, { force: true, recursive: true });
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
