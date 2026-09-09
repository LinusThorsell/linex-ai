import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  checkRepositoryM2rHandoff,
  validateM2rHandoffDocuments,
} from '../../tooling/checks/m2r-handoff.mjs';

test('active repository documentation has no stale M2R gate status', () => {
  assert.doesNotThrow(checkRepositoryM2rHandoff);
});

test('handoff check rejects stale active M2R status wording', () => {
  for (const stale of [
    'The active development trajectory is now the ADR-0016 Milestone 2R bridge.',
    'Treat the current M2.5 schema as a characterization baseline only.',
    'M2R.3 remains incomplete.',
    'Milestone 3 work remains blocked.',
  ]) {
    assert.throws(
      () => validateM2rHandoffDocuments([['docs/development/example.md', stale]]),
      /active stale M2R-blocked wording/u,
    );
  }
});

test('handoff check permits explicitly historical implementation records', () => {
  assert.doesNotThrow(() =>
    validateM2rHandoffDocuments([
      ['docs/implementation-plan.md', 'M2R.3 remains incomplete.'],
      ['docs/adr/0016-example.md', 'Milestone 3 work remains blocked.'],
      ['docs/requirements-traceability.md', 'M2R and Milestone 2R are incomplete.'],
    ]),
  );
});
