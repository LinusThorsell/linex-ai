import { writeSync } from 'node:fs';

const [target, owner, detail] = process.argv.slice(2);

if (!target || !owner || !detail) {
  writeSync(2, 'deferred-target requires a target, owning work package, and explanation\n');
  process.exit(64);
}

writeSync(2, `${target} is not available in M1.5; ${owner} owns ${detail}.\n`);
process.exit(2);
