import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const example = readFileSync(`${root}/.env.example`, 'utf8');
const activeLines = example
  .split('\n')
  .map((line) => line.trim())
  .filter((line) => line && !line.startsWith('#'));

if (activeLines.length > 0) {
  throw new Error(`M1.1 .env.example must remain documentation-only: ${activeLines.join(', ')}`);
}

const forbiddenPatterns = [
  /-----BEGIN [A-Z ]*PRIVATE KEY-----/,
  /(?:token|secret|password|passwd|api[_-]?key)\s*=\s*\S+/i,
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

console.log('.env.example is documentation-only and secret-safe for M1.1.');
