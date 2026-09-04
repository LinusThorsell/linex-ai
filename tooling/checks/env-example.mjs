import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const example = readFileSync(`${root}/.env.example`, 'utf8');
const activeLines = example
  .split('\n')
  .map((line) => line.trim())
  .filter((line) => line && !line.startsWith('#'));
const entries = new Map();
for (const line of activeLines) {
  const match = /^(LINEX_[A-Z0-9_]+)=(.*)$/.exec(line);
  if (!match) throw new Error(`invalid .env.example assignment: ${line}`);
  if (entries.has(match[1])) throw new Error(`duplicate .env.example setting: ${match[1]}`);
  entries.set(match[1], match[2]);
}

const configSource = readFileSync(`${root}/crates/manager/src/config/mod.rs`, 'utf8');
const settingBlock = configSource.match(/pub const SETTING_NAMES:[\s\S]*?= &\[([\s\S]*?)\n\];/);
if (!settingBlock) throw new Error('could not locate authoritative Rust SETTING_NAMES');
const constants = {
  PUBLIC_URL: 'LINEX_PUBLIC_URL',
  UI_URL: 'LINEX_UI_URL',
  DATABASE_URL: 'LINEX_DATABASE_URL',
  DATABASE_URL_FILE: 'LINEX_DATABASE_URL_FILE',
  DATABASE_MIGRATION_URL: 'LINEX_DATABASE_MIGRATION_URL',
  DATABASE_MIGRATION_URL_FILE: 'LINEX_DATABASE_MIGRATION_URL_FILE',
  ENCRYPTION_ACTIVE_KEY_FILE: 'LINEX_ENCRYPTION_ACTIVE_KEY_FILE',
};
const expected = new Set(
  [
    ...settingBlock[1].matchAll(
      /"(LINEX_[A-Z0-9_]+)"|\b(PUBLIC_URL|UI_URL|DATABASE_URL_FILE|DATABASE_URL|DATABASE_MIGRATION_URL_FILE|DATABASE_MIGRATION_URL|ENCRYPTION_ACTIVE_KEY_FILE)(?![A-Z0-9_]),?/g,
    ),
  ].map((match) => match[1] ?? constants[match[2]]),
);
const actual = new Set(entries.keys());
const missing = [...expected].filter((name) => !actual.has(name));
const extra = [...actual].filter((name) => !expected.has(name));
if (missing.length || extra.length) {
  throw new Error(
    `.env.example schema drift: missing [${missing.sort().join(', ')}], extra [${extra.sort().join(', ')}]`,
  );
}

const secretSettings = [...expected].filter(
  (name) =>
    name.endsWith('_FILE') ||
    name.endsWith('_FILES') ||
    name.endsWith('_KEY') ||
    name.endsWith('_TOKEN') ||
    name.includes('_SECRET') ||
    name.endsWith('DATABASE_URL') ||
    name.endsWith('DATABASE_MIGRATION_URL') ||
    name.endsWith('ACCESS_KEY_ID'),
);
for (const name of secretSettings) {
  if (entries.get(name) !== '') throw new Error(`${name} must remain blank in .env.example`);
}

const forbiddenPatterns = [
  /-----BEGIN [A-Z ]*PRIVATE KEY-----/,
  /(?:token|secret|password|passwd|api[_-]?key)[ \t]*=[ \t]*\S+/i,
  /(?:postgres|mysql|mongodb):\/\/[^\s:@]+:[^\s@]+@/i,
  /gh[opusr]_[A-Za-z0-9]{20,}/,
  /sk-[A-Za-z0-9_-]{20,}/,
];
for (const pattern of forbiddenPatterns) {
  if (pattern.test(example)) throw new Error(`.env.example matched forbidden pattern ${pattern}`);
}

const unexpectedEnvFiles = readdirSync(root).filter(
  (name) => name.startsWith('.env') && name !== '.env.example',
);
if (unexpectedEnvFiles.length > 0) {
  throw new Error(`unexpected environment file(s): ${unexpectedEnvFiles.join(', ')}`);
}

const gitignore = readFileSync(`${root}/.gitignore`, 'utf8');
for (const rule of ['.env', '.env.*', '!.env.example', '*.key', '*.pem']) {
  if (!gitignore.split('\n').includes(rule)) throw new Error(`.gitignore is missing ${rule}`);
}

console.log('.env.example exactly matches the M1.4 typed schema and contains no secret values.');
