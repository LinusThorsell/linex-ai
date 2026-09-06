import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = JSON.parse(readFileSync(`${root}/tooling/pins.json`, 'utf8'));

function output(command, args) {
  try {
    return execFileSync(command, args, {
      cwd: root,
      encoding: 'utf8',
      env: { ...process.env, COREPACK_ENABLE_DOWNLOAD_PROMPT: '0' },
      stdio: ['ignore', 'pipe', 'pipe'],
    }).trim();
  } catch (error) {
    const detail = error.stderr?.toString().trim() || error.message;
    throw new Error(`${command} ${args.join(' ')} failed: ${detail}`, { cause: error });
  }
}

function expectVersion(name, actual, expectedPattern) {
  if (!expectedPattern.test(actual)) {
    throw new Error(`${name} version mismatch: received "${actual}"`);
  }
  console.log(`${name}: ${actual}`);
}

expectVersion(
  'rustc',
  output('rustc', ['--version']),
  new RegExp(`^rustc ${pins.toolchains.rust.replaceAll('.', '\\.')}(?: |$)`),
);
expectVersion(
  'cargo',
  output('cargo', ['--version']),
  new RegExp(`^cargo ${pins.toolchains.cargo.replaceAll('.', '\\.')} `),
);
expectVersion(
  'clippy',
  output('clippy-driver', ['--version']),
  new RegExp(`^clippy ${pins.toolchains.clippy.replaceAll('.', '\\.')} `),
);
expectVersion(
  'rustfmt',
  output('rustfmt', ['--version']),
  new RegExp(`^rustfmt ${pins.toolchains.rustfmt.replaceAll('.', '\\.')} `),
);
expectVersion('node', output('node', ['--version']), new RegExp(`^v${pins.toolchains.node}$`));
expectVersion(
  'pnpm',
  output('corepack', ['pnpm', '--version']),
  new RegExp(`^${pins.toolchains.pnpm.replaceAll('.', '\\.')}$`),
);
expectVersion(
  'Docker Compose',
  output('docker', ['compose', 'version', '--short']),
  new RegExp(`^v?${pins.tools.dockerCompose.version.replaceAll('.', '\\.')}$`),
);
expectVersion(
  'actionlint',
  output('actionlint', ['-version']),
  new RegExp(`^${pins.tools.actionlint.version.replaceAll('.', '\\.')}\\n`),
);
expectVersion(
  'Chromium',
  output('chromium', ['--version']),
  new RegExp(`^Chromium ${pins.tools.chromium.version.replaceAll('.', '\\.')}(?: |$)`),
);
