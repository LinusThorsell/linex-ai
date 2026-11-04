# ADR-0023: Shared provider delivery identity with project references

- Status: Implementation decision within the approved v1 specification
- Date: 2026-11-04
- Spec references: §§4.4–4.5, 6.7, 8.2, 10.1, 20, 25.2
- Corrects: ADR-0022's initial delivery storage design

## Context and decision

A GitHub connection/repository can serve multiple projects. Connection-level
delivery deduplication must not give the first routed project exclusive ownership
of the delivery, nor expose one project's records to another project's members.

Forward migration 16 adds an immutable connection-level identity ledger containing
bounded transport metadata and the body digest. Its natural key is organization,
connection and external delivery ID. Runtime can insert but cannot select, update
or delete ledger rows. Its forced RLS admits insertion only through a currently
authorized project selecting the connection; no new helper or routine is needed.

`task_deliveries` remains the immutable project reference with its existing IDs,
ownership, read policies and downstream command/event foreign keys. Its delivery
key becomes project-scoped. A composite foreign key binds every reference's
provider, event, versions and digest to the shared immutable identity. Generated
version keys map absent versions to empty strings; stored versions cannot be empty,
so absence remains distinct without inventing a provider version.

The Rust transaction rechecks current project authorization and selected mapping,
inserts the connection identity with conflict suppression, then inserts or reads
the project reference. A changed shared identity fails the composite foreign key
and rolls back. It never reads another project's reference or the private ledger.
Different projects receive separate reference IDs for the same connection identity.
The operation remains a storage contract; M4.2/M8 own authenticated event routing.

Existing delivery rows are backfilled into the ledger without rewriting their
meaning. Migrations 1–15 remain frozen. No role, provider permission, raw payload
storage, public route or worker capability is added. Retention/purge remains with
its owning package; runtime gains no delete privilege.

## Verification and consequences

Tests cover concurrent routing to projects sharing a connection, commands bound
to each local reference, replay, conflicting transport metadata/digest rollback,
unselected connections, foreign tenants, revoked/Viewer access, project-only RLS,
ledger read/update/delete denial and preservation through the schema-15 upgrade.
Exact catalog, clean/every-prefix migrations and Compose qualify schema 16.

The ledger duplicates bounded diagnostic metadata to preserve existing project
records and their access boundary. It adds one relation and a composite integrity
index; it introduces no cross-project source reads or callable database logic.
