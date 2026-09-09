import { readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(fileURLToPath(new URL('../../', import.meta.url)));
const historicalRecords = new Set([
  'docs/implementation-plan.md',
  'docs/requirements-traceability.md',
]);
const staleStatusPatterns = [
  /\bactive development trajectory is now (?:the )?ADR-0016 Milestone 2R bridge\b/iu,
  /\bTreat the current M2\.5 schema as a characterization baseline only\b/iu,
  /\bM2R(?:\.3)?(?: and Milestone 2R)? (?:is|are|remains?) incomplete\b/iu,
  /\bMilestone 3(?:[–-]10)?(?: work)? (?:is|remains?) blocked\b/iu,
];

function markdownFiles(directory) {
  const files = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) files.push(...markdownFiles(path));
    if (entry.isFile() && entry.name.endsWith('.md')) files.push(path);
  }
  return files;
}

export function validateM2rHandoffDocuments(documents) {
  for (const [path, source] of documents) {
    if (historicalRecords.has(path) || path.startsWith('docs/adr/')) continue;
    for (const pattern of staleStatusPatterns) {
      if (pattern.test(source)) {
        throw new Error(
          `${path} contains active stale M2R-blocked wording (${pattern.source}); ` +
            'historical status belongs only in an ADR, the implementation plan, or traceability evidence.',
        );
      }
    }
  }
}

export function checkRepositoryM2rHandoff() {
  const paths = [
    join(root, 'README.md'),
    join(root, 'CONTRIBUTING.md'),
    ...markdownFiles(join(root, 'docs')),
  ];
  validateM2rHandoffDocuments(
    paths.map((path) => [relative(root, path), readFileSync(path, 'utf8')]),
  );
}

const invokedDirectly = process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1];
if (invokedDirectly) {
  checkRepositoryM2rHandoff();
  console.log('Active documentation consistently records the completed M2R handoff.');
}
