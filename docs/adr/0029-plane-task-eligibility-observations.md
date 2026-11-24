# ADR-0029 Plane task eligibility observations

- Status: Implementation decision within the approved v1 specification
- Work package: M4.6
- Extends: ADR-0024 and ADR-0028

## Decision

Use two facts from the independently retrieved work item. Its provider update
time orders changes to the displayed metadata. The database time of the
scoped read establishes the freshness of the command eligibility decision.

A newer known provider time can advance both facts. When both reads lack a
provider time, the leased independent read can renew eligibility under the
current project revision. The stored display metadata is preserved. When
the provider times are equal, a new independent read can renew the same
decision or establish one for a new project revision. Contradictory decisions
at an equal provider time and the same project revision remain ineligible
until a newer provider version or project revision qualifies. An older
provider time or the loss of a previously known time preserves the retained
facts and their existing expiry.

Keep the delivery lease, provider limiter, task and connection scope, and
project-readiness checks from ADR-0024. The persisted proof still uses the
existing database-observed validity window from ADR-0028. Preparation still
independently verifies the inputs before it schedules an execution.

This decision applies to reads already authorized by Plane ingestion. An idle
task without a new authorized read still needs refreshed provider evidence.
The existing monitoring fallback can use a historical setup label to observe
lifecycle changes. Its reads invalidate any proof that would admit a browser
command and preserve previous denials. The project's current setup is required
to qualify scheduling.

## Verification

Exercise ordered, equal and unknown provider times in application tests. Use
the runtime-role ingestion fixture to expire a command proof, renew it from
an independent unversioned read, and accept a browser command on the resulting
task. Rotate the webhook secret, then exercise a new signed delivery that can
still cancel an existing task after trigger removal. Prove those monitoring
reads do not allow a browser command. The implementation uses the existing
schema-21 columns and policies.
