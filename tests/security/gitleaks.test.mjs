import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = JSON.parse(readFileSync(join(root, 'tooling/pins.json'), 'utf8'));
const summary = readFileSync(join(root, 'spec.md'), 'utf8')
  .split('\n')
  .find((line) => line.startsWith('Codex account/API key,'));
assert.ok(summary, 'credential milestone summary must exist');
const syntheticKey = createHash('sha256')
  .update('safe synthetic scanner fixture')
  .digest('base64url');
const credential = `api_key = "${syntheticKey}"`;

for (const [name, filename, content, shouldDetect] of [
  ['specification prose', 'spec.md', `${summary}\n`, false],
  ['prose after line-number changes', 'spec.md', `${'\n'.repeat(1200)}${summary}\n`, false],
  ['same prose outside the specification', 'other.md', `${summary}\n`, true],
  ['standalone credential', 'spec.md', `${credential}\n`, true],
  ['credential on the same line as prose', 'spec.md', `${summary} ${credential}\n`, true],
  ['credential beside prose', 'spec.md', `${summary}\n${credential}\n`, true],
]) {
  test(`Gitleaks handles ${name}`, () => {
    const fixture = mkdtempSync(join(tmpdir(), 'linex-gitleaks-'));
    try {
      for (const config of ['.gitleaks.toml', '.gitleaksignore']) {
        copyFileSync(join(root, config), join(fixture, config));
      }
      writeFileSync(join(fixture, filename), content);
      const result = spawnSync(
        'docker',
        [
          'run',
          '--rm',
          '--volume',
          `${fixture}:/repo:ro`,
          pins.containers.gitleaks,
          'dir',
          '--config',
          '/repo/.gitleaks.toml',
          '--gitleaks-ignore-path',
          '/repo/.gitleaksignore',
          '--no-banner',
          '--redact=100',
          '--report-format',
          'json',
          '--report-path',
          '-',
          '/repo',
        ],
        { encoding: 'utf8', timeout: 30_000 },
      );
      assert.ifError(result.error);
      assert.equal(result.status, shouldDetect ? 1 : 0, result.stderr);
      const findings = JSON.parse(result.stdout || '[]');
      if (shouldDetect) {
        assert.ok(
          findings.some(
            (finding) =>
              finding.RuleID === 'generic-api-key' && finding.File === `/repo/${filename}`,
          ),
          'expected credential-pattern finding',
        );
      } else {
        assert.deepEqual(findings, []);
      }
    } finally {
      rmSync(fixture, { recursive: true, force: true });
    }
  });
}
