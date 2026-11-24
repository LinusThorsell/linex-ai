# Durable task jobs

Forward migration 19 implements [ADR-0026](../adr/0026-durable-task-jobs.md).
Run `manager migrate` before starting Manager replicas that require schema 19.
The migration reads schema-18 intents under migration ownership, inserts the
internal jobs and dispatch rows, and restores forced RLS within the migration
transaction. The original intent IDs, availability timestamps, and references
carry forward. Provider effect intents stay in the transition ledger.

## Identity and payload

An internal intent and its job share one UUIDv7. The job stores its immutable
tenant/project/task/issuing revision, kind, version, priority and optional exact
execution. The related intent and event retain settings, lineage and command
provenance. Composite foreign keys and the enqueue policy bind the job to its
issuer. The queue has no generic source-bearing JSON payload.

| Version-one kind                      | Eligible consumer                                                                                                          |
| ------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `prepare_attempt`                     | Verified Plane ticket and a real immutable input snapshot submitted through the normal M4.3 claim and authorization guards |
| `provision_worker`                    | Current execution binding and a trusted checkout result                                                                    |
| `run_readiness`, `run_implementation` | Current execution binding and the corresponding independent stage result                                                   |
| `verify_and_publish`                  | Deterministic checks and an independent publication observation                                                            |
| `cleanup_worker`                      | Exact retained execution obligation                                                                                        |
| `verify_merge`                        | Delayed merge verifier with current command authority, exact head and independent requirements                             |

The Manager starts the cleanup consumer. The other typed jobs remain durable
until their respective trusted input producers are available. The schema-19
cleanup consumer can verify the absence of external resources because every
execution assignment is limited to a reservation with no worker, server, or
boot generation. Worker deployment requires an independently verified cleanup
handler and a new payload version for obligations involving real resources.
A successful cleanup completes a current cancellation through the usual
workflow path while ordinary access is available. If access has ended, the
retained disposition records completion of that exact cleanup obligation.
It does not read the hidden task or reauthorize progress.

The trusted execution handler can reload the current execution binding, phase
and lineage from a live job lease. The read rechecks the task revision and
lease in the same transaction. For a verified checkout on a reservation,
the reservation epoch, checkout transition and job disposition use the same
transaction and fence. The reservation carries no worker identity or capability.

Unsupported versions dead-letter before invoking a handler. The schema
rejects job kinds outside the internal contract. Unconfigured verifiers do not
claim pending jobs in their lane. Queued progress invalidated by a task
revision, lifecycle barrier, or authorization change may be disposed of as
stale. Resumption requires current scheduling authority and a fresh current
revision.

## Transactions and leases

1. The issuing transition commits projection, event, audit, execution facts,
   intent, job and routing together. No post-commit enqueue is needed.
   Replay of an accepted command returns its original issuing revision.
2. Dispatch reads at most 16 due identities per kind in database-time order,
   with priority breaking equal due times. It has no payload grants in its
   unscoped context. Each claim locks one exact scoped job with
   `FOR UPDATE SKIP LOCKED`, then updates that job's dispatch timestamp.
3. A claim increments the delivery attempt and the monotonic fence. It grants
   a 30-second lease with renewal capped at 120 seconds from claim. A result
   must still match the exact organization, job, owner and fence. A distinct
   task revision, execution revision/fence, assignment epoch and current
   authorization are checked for workflow results.
4. Workflow results take the existing actor lock when applicable, followed
   by organization, project and task/runtime locks. The adapter stages the
   authorized transition, switches to the exact job context, locks the job,
   then writes its fenced disposition and updates the dispatch row. A
   database-time check in the final write runs after the job lock is
   acquired. An expired, superseded or failed write rolls back the task,
   event, audit, execution facts and newly issued work. The terminal job
   references the resulting task event revision when one was committed.
5. Renewal, failure and safe release take only job and dispatch locks, in
   that order. Lifecycle and command transactions use their existing
   aggregate order and insert only fresh job identities. Provider I/O and
   independent verification occur between claim and finalization.

The Manager uses PostgreSQL wall-clock timestamps for lease decisions.
A former owner cannot renew, finish, fail or release after expiry. A
successor can reclaim the same durable identity with a higher fence.
A stale worker epoch can never be substituted for a current job lease, or
vice versa.

## Recovery and handoff

A crash before the issuing transaction commits leaves no partial job. A crash
after commit leaves a due job. Process death after claim leaves a lease that
another replica can recover. A failed or uncertain commit can be observed
through durable state. Old handles cannot overwrite a finished result.

Transient failures back off for approximately 2 to 31 seconds with stable
jitter based on the job ID and delivery attempt. At five attempts, retryable
failure or another expiry dead-letters the job with a bounded safe reason.
The execution retry policy remains §11.3 and runs only through the task
state machine. Retries of job delivery do not create another execution.
Leases, dispositions, deadlines and errors persist in the job row.

On shutdown, the Manager stops polling and claiming, then gives its current
cleanup operation up to five seconds from the start of handling to finish.
An unstarted claim can be returned without an uncertain effect. A timed-out
operation is recovered from its committed state or expired lease. One
authoritative outcome can commit. This guarantee does not make external
delivery exactly once.

M4.5 owns outbox attempts, provider effect identity and reconciliation, and
audited retry or discard. Plane mutations and the merge mutation remain
provider-facing intents. A future handler must independently reconcile an
uncertain provider effect before repeating it. M4.2 retains its specialized
Plane eligibility and raw-expiry processor.

Schema 20 consumes the provider-facing intents through the [provider
outbox](provider-outbox.md). The internal job vocabulary and cleanup lease
remain as described here. In particular, merge verification stays a job and
the provider mutation has its own scoped effect identity.

The M4.7 test composition supplies trusted execution and verification inputs
through these job boundaries. A successful leased merge verification admits
the existing merge effect in the same transaction as the task transition and
job result. [Walking skeleton](walking-skeleton.md)
