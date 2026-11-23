# Plane delivery ingestion

[ADR-0024](../adr/0024-plane-delivery-ingestion.md) defines the admission,
object retention and task transaction boundaries. Migration 17 adds
`plane_ingested_deliveries` and `plane_ingestion_queue`. It preserves
the immutable connection ledger and project delivery references established
by ADR-0023, and does not reinterpret setup receipts as deliveries.

## What HTTP 200 means

The existing `POST /webhooks/plane/{locator}` callback shares the durable
per-IP webhook rate limiter. It accepts unambiguous Plane headers and up to
1 MiB of JSON bytes. The adapter authenticates the bytes before deserialization
and rejects mismatched routing. The callback locator only selects the persisted
project and signing secret.

The Traefik Plane callback router disables access logs and traces for this
path. Apply the same exclusion at any ingress in front of the Manager.
The Compose smoke check verifies that a synthetic locator stays out of both
Traefik and Manager logs while ordinary webhook access logs are emitted.
[Traefik router access logging](https://doc.traefik.io/traefik/v3.7/observe/logs-and-access-logs/#per-router-access-logs)

In a deployment with the private S3 store configured, a successful response
means the normalized event, private raw body and next disposition are durable.
Both legacy and v2 deliveries are supported. Comments, archives and deletes
retain their normalized data for later authorized consumers. A minimal delete
or comment with no project identity cannot qualify setup or authorize a
workflow effect.

An exact authenticated replay preserves the same result. Reusing a delivery
ID with changed metadata or bytes is rejected. Plane v2 can assign another
delivery ID on retry. The signed event ID is retained independently of the
delivery ID, and work-item uniqueness is enforced across both.

## Failure recovery and expiry

The reservation transaction creates the project reference, normalized event,
opaque object key and scheduled deletion. It pins the active mapping,
connection and project/secret generations. If the process stops before the
object write or before the acceptance commit, an exact, currently authorized
retry can finish the reservation. Conditional S3 puts preserve an object
already written to that key. An uncertain response is reconciled by reading
and hashing that exact object, without replaying a successful write.

The private bucket must allow the configured Manager credential to put, get and
delete objects under `plane-webhooks/`. The service creates no public ACLs,
links or raw-payload API. Give the application no bucket-listing or policy
management permission for this workflow. Configure a private bucket with
encrypted storage and no retention lock. Keep the live bucket unversioned so
deleting an object removes its stored version. Keep versioned backups in
separate storage under the backup retention policy.

PostgreSQL establishes the seven-day expiry at reservation. The Manager stops
granting uploads one minute before expiry and bounds each S3 request to eight
seconds. It claims exact-key deletion at expiry, including
for an abandoned reservation, and retries until the object is gone. Exact
accepted replays do not restore expired raw bytes. Tenant and ordinary
administrator views expose neither raw payloads nor opaque object keys.

## Task eligibility

Create and update deliveries cause an independent, scoped read through the
shared connection limiter. A database lease serializes the reads for a
project across replicas. The processor never treats arrival order, delivery
IDs or unknown versions as provider state. The final transaction rechecks
tenant/project lifecycle and the admitted mapping, secret and settings,
and requires current independent setup observations. It binds the exact
settings revision and atomically publishes the queued task, initial event,
system audit record and delivery disposition.

Every recognized assignee must match the configured automation account.
The trigger label uses the independently discovered label ID. A matching
existing task, including failed or canceled history, prevents another task.
That lifetime identity also prevents Linex's status-label writes for a
task from introducing a duplicate. Status updates and comment authorization
remain with the lifecycle and collaboration packages.

Codex health, machine authority, and secret verification remain prerequisites
to enabling a project. The integration fixtures seed a schedulable project
to exercise the task transaction without creating a production readiness
override. No worker or execution starts from this package.

For an existing task, the M4.3 transition path consumes the same independent
read and can commit a human-change transition with its delivery disposition.
See [task transitions](task-transitions.md#plane-and-project-lifecycle).
