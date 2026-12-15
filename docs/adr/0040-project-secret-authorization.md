# ADR-0040 — Project secret authorization and immutable execution pins

- Status: Implementation decision within the approved v1 specification
- Work package: M5.4
- Spec references: §§4.4, 6.7, 8.4, 15, 25.2
- Extends: ADR-0001, ADR-0002, ADR-0020, ADR-0036

An organization owns each logical secret and its append-only value versions.
An Owner or scoped Platform Administrator approves a project grant with an
exact registry hostname and namespace prefix or an explicit set of environment
stages. Project settings select an approved grant and an immutable version.
Operators may configure those references within the approved scope. Metadata
queries never select the envelope table. The envelope table has a separate
RLS policy for maintenance and for tightly scoped Manager operations.

An execution pins approved bindings from its immutable settings revision.
Replacing a value advances its head without changing existing pins. New
admissions evaluate the current logical secret, grant, version and project grant
generation. Project deletion invalidates the generation, and restore keeps that
fence and all historical references. The organization and project locks order
grant/value revocation against new claims and stage admissions across replicas.
The existing assignment and execution fence remain mandatory at admission.
Public HTTP exposes metadata and conditional write-only mutations. Supervisor
transport and process materialization belong to M5.5 and M5.6.

The existing envelope binds tenant, logical secret, version and secret type.
Rotation changes only key label, nonce and ciphertext. Each envelope has an
immediate key-catalog foreign key for independent retirement proof. Migration
28 is forward-only. Migration 1–27 bytes and existing history are retained.
