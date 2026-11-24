# ADR-0035 Recovery of leased Git effects

- Status: Implementation decision within the approved v1 specification
- Extends: ADR-0026, ADR-0027, ADR-0034
- Spec references: §§4.4, 5.2–5.3, 8.3–8.4, 10.4, 11.1, 17 and 25

Merge verification and send admission use the target and method from the task's
immutable settings revision. Manager reads that revision in the exact task
scope. A changed head invalidates the command and retires an unsent effect in
the same fenced transaction. Waiting for requirements or provider reads is
scheduled separately from attempts to send a mutation.

A merge takeover can clear an unresolved send only after the provider has
established that the effect did not apply and excluded application by older
send generations. An unmerged PR or missing receipt alone cannot provide that
guarantee. The test provider can make that determination with a serialized
effect fence. A future adapter that lacks equivalent provider guarantees must
keep the outcome unresolved. The provider request carries the pinned target
and head, and the test provider enforces both when applying the mutation.

Publication uses the existing verification job as its effect identity. The
Manager records the admitting fence on the exact live job before calling
the provider. Later handlers reconcile this identity without issuing a second
mutation on the strength of an absent observation. Only a definitive rejection
under the admitting lease can clear the marker. Migration 23 adds the marker
and the scoped settings read, preserving migrations 1–22. Provider permissions,
human roles, routes and credentials retain their existing scope.
