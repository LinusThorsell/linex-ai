# ADR-0031 Bind task eligibility to the latest setup operation

- Status: Implementation decision within the approved v1 specification
- Work package: M4.6
- Extends: ADR-0024, ADR-0028, ADR-0029 and ADR-0030

## Decision

Retain the latest project setup operation number on the project. Creating a
setup operation advances that number in the same locked transaction as the
operation and audit record. Replays and requests that join an existing
operation use the committed number. The setup overview already considers
only the latest operation when qualifying a project.

A signed, leased Plane item read records the setup operation number that
qualified its ticket proof. The task projection and browser command path
require this number to match the project's latest setup operation, in
addition to the existing time and project-revision checks. A newly queued
setup operation invalidates prior proofs immediately. A later read can
qualify a fresh proof after that setup operation succeeds. A historical
setup observation retains lifecycle-monitoring authority.

Use the existing project-configuration write path and task read scope.
Neither the browser nor the command service gains access to the setup
catalog or to provider credentials. Both operation numbers are internal
and the existing API shapes remain stable.

## Compatibility and verification

Extend the in-progress migration 21. Backfill the highest operation number
for retained projects. Retained tasks have unknown ticket proofs until a
qualified observation supplies one. The guards use the typed monotonic
operation number so equal database timestamps cannot substitute for it.

Verify that a fresh, otherwise valid proof fails both action projection and
command acceptance after a scoped setup admission. Use the signed Plane
reader to confirm that the latest qualified setup operation is recorded.
Exercise populated upgrades and exact runtime catalog and RLS checks.
