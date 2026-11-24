# ADR-0033 Browser task Plane eligibility refresh

- Status: Approved for M4.6 by the product owner
- Extends: ADR-0024 and ADR-0028 through ADR-0032
- Spec references: §§4.4, 9.1–9.2, 11.1, 17–18, 20 and 24–25

## Decision

An authorized browser command that depends on Plane eligibility can request one
independent work-item read when the persisted proof is missing or stale.
Manager derives the organization, project, connection, workspace, Plane project
and work item from the task and current setup. The browser supplies command
intent and expected task state. Command replay, invalid state or revision,
missing GitHub readiness, and commands that do not need ticket eligibility
require no Plane request. A known current denial uses the retained verdict.

Credential checkout is a Manager operation conducted under the exact task
scope, current session and command capability, with a reason for cross-tenant
administration. It requires the configured connection's current credential
version and current, successful project setup. The runtime role can select the
scoped credential for this read and use the connection's shared limiter.
Manager commits a scoped audit of the request admission before contacting
Plane. The existing adapter performs one bounded, read-only work-item request
through the normal limiter. Credentials stay inside the Manager.

The provider request runs outside database transactions. Before applying a
response, Manager rechecks the original session, actor, exact command intent,
task and project revisions, current setup, and the configured credential and
provider route. The same observation-ordering rules as ADR-0029 determine
whether a matching response can renew the persisted ticket proof. Accepted
commands use the existing transition and durable operation transaction. A
failed or superseded read cannot accept a command. The ordinary task reads
and live stream use only committed facts.

## Verification

Exercise the browser command through two Manager instances with a fake-backed
Plane port and the production PostgreSQL role. Verify missing or stale proof,
ineligibility, a substituted resource, stale state, authority withdrawal during
a read, shared budget, audit, and replay. Verify forced RLS denies a Viewer or
an unrelated task from using the scoped credential path. Migration 21 carries
the new policies. Periodic reconciliation remains in M8.7.
