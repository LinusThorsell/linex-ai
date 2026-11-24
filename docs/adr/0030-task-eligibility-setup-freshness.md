# ADR-0030 Task eligibility setup freshness

- Status: Implementation decision within the approved v1 specification
- Work package: M4.6
- Extends: ADR-0024, ADR-0028 and ADR-0029

## Decision

Store the qualifying project setup observation time alongside the retained
Plane ticket observation, verdict and project revision. The existing leased
Plane reader supplies both times from PostgreSQL-observed facts and rechecks
the qualified target before recording them. A historical setup observation
retains its existing lifecycle-monitoring authority.

Use the same freshness checks for the browser action projection and command
acceptance. The Plane observation must be less than two minutes old, the
supporting setup observation must still satisfy the existing five-minute
setup window, and the project revision must match. Reject backwards time
and a setup observation later than the ticket observation. Exact replay uses
the originally committed command receipt. Preparation still independently
verifies its inputs before it schedules execution.

Keep the setup time on the scoped task projection. Browser roles continue to
use existing task authority. The setup observation catalog and provider
credentials retain their existing access policies. The public response and
task timeline retain their existing fields.

## Compatibility and verification

Add the nullable setup time with the other proof fields in forward migration
21 while it is under qualification. Schema-20 tasks retain unknown evidence.
The proof fields must be present together. Keep migrations 1–20 and their
executable bindings frozen.

Exercise the two independent expiry boundaries in the application and test
the same scoped task through the real Plane reader, task projection and
browser command repository. Qualify the exact runtime grants, clean and
retained-data upgrades, and startup compatibility.
