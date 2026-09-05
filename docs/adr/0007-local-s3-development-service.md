# ADR-0007: Use VersityGW for local S3-compatible development storage

- Status: Accepted
- Date: 2026-09-04
- Deciders: Product owner and implementation owner
- Spec references: Sections 6.4, 21.1, 21.2, 24, 25.3, 26
- Work packages: M1.5, M3.1, M7.5, M9.6b

## Context

The specification names `Manager-MinIO` as the local S3-compatible service. The
last open-source MinIO distribution was archived on 2026-04-25 and is
unmaintained. Its final OSS release is affected by GHSA-xh8f-g2qw-gcm7
(CVE-2026-42600), an authenticated internode path-traversal issue that is fixed
only in later MinIO AIStor distributions under a different distribution and
licensing model. The advisory states that single-node standalone deployments do
not register the affected route, so the exact M1.5 topology would not be
vulnerable to that path. The archived support state and absence of an OSS patched
line nevertheless make MinIO a poor new development dependency, and a later
topology change could invalidate that mitigation silently.

M1.5 needs only a private, single-node S3-compatible development service and a
narrow protocol smoke test. It does not implement the production object-store
adapter, tenant object authorization, presigned URLs, or production storage.
Changing the prescribed local implementation is nevertheless an approved-
technology and security-boundary decision, so it must be explicit before the
Compose stack is implemented.

VersityGW v1.7.0 is an actively supported Apache-2.0 S3-compatible gateway with
an official multi-architecture image, a published security policy, and a POSIX
backend suitable for disposable local development. At review time, its GitHub
Security Advisory list contained no published advisory affecting v1.7.0. An
empty advisory list is not proof that the software is vulnerability-free.

## Decision drivers

- Do not knowingly add an archived image with an unresolved published advisory.
- Keep local buckets and objects private and credentials out of image layers,
  command lines, logs, and Manager configuration.
- Exercise real signed S3 object operations without prematurely implementing the
  production S3 adapter owned by M3.1 and M7.5.
- Pin every image by immutable digest and preserve reproducible local and CI use.
- Keep the local service replaceable because S3 compatibility is the product
  boundary, not the chosen development server.

## Considered options

### Option A — Final open-source MinIO and MinIO Client images

This most literally follows the existing `Manager-MinIO` wording and offers a
mature S3 test surface. Although the cited advisory does not affect the proposed
single-node standalone topology, it was rejected because the OSS repository is
archived, its final line has no patched release for affected distributed
topologies, and the available patched MinIO AIStor distribution is not a drop-in
continuation of the reviewed OSS license and supply-chain assumptions.

### Option B — MinIO AIStor

This contains a fix for the cited advisory and retains MinIO lineage. It was
rejected for M1.5 because its current distribution and license would add a new
commercial-product dependency solely for local development. Adopting it later
would require an independent license and operational review.

### Option C — VersityGW v1.7.0

This provides the bounded S3 operations M1.5 requires, is currently supported,
and uses Apache-2.0. Its smaller deployment history than MinIO and incomplete
S3 surface are residual risks, which are bounded by using it only in local and
CI development scaffolding and by testing only the required protocol subset.

### Option D — Repository-owned fake object service

This could implement only the test paths, but would risk testing a self-defined
protocol rather than a real S3 implementation and would create premature
production-adapter code. It was rejected.

## Decision

M1.5 replaces the specifically named local `Manager-MinIO` implementation with
VersityGW v1.7.0, pinned as:

`docker.io/versity/versitygw:v1.7.0@sha256:c4cbd9d9cb8dedbb055ac788dbd02635651b9b1cebac95b095b3217231aa87ad`

The service is local/CI infrastructure only. It uses the POSIX backend, an
internal-only Compose network, a private shared bucket named
`linex-local-artifacts`, a non-root runtime, a read-only root filesystem, and a
dedicated writable data volume. Its optional WebGUI and administrative surfaces
are disabled and no storage port is published to the host.

Synthetic credentials are generated into ignored mode-0600 files and mounted as
Compose secrets. A wrapper reads the secret files into the service environment
without placing values in the image, Compose command, health check, or logs.
Manager receives no object-store endpoint or credential in M1.5 because the
production S3 adapter remains deferred.

Bucket initialization is a one-shot, idempotent, signed S3 operation. The smoke
test uses a narrow repository-owned SigV4 client based only on the Node standard
library to create the bucket if absent, upload a unique opaque object, download
and hash-compare known synthetic bytes, prove anonymous retrieval is denied,
and remove only that exact object. It must also prove the bucket is not public.

The production boundary remains a generic externally operated S3-compatible
endpoint. VersityGW is not selected or recommended as the production object
store by this decision.

## Consequences

### Positive

- The local stack avoids the archived MinIO OSS release and its known advisory.
- Tests exercise signed requests against a real S3-compatible server without a
  new application crate, provider port, SDK, or production configuration.
- Storage credentials and data remain isolated from Manager and the host edge.
- The image has an active support policy and a permissive, documented license.

### Negative and residual risk

- VersityGW has less production history and a smaller compatibility surface than
  MinIO. Passing M1.5 tests proves only the operations exercised by those tests.
- No currently published advisory is not evidence that v1.7.0 has no unknown
  vulnerabilities. The service remains in the trusted local storage boundary.
- A single-node POSIX backend does not model production object-store durability,
  TLS, IAM breadth, bucket-policy complexity, versioning, or replication.
- Developers must reset the narrowly scoped Compose data volume when intentionally
  rotating the generated local storage credentials.

### Follow-up

- M3.1 defines the provider-neutral `ObjectStore` port and conformance harness.
- M7.5 implements the production S3 adapter, opaque ownership enforcement, and
  authorized artifact operations.
- M9.6b reviews production external S3 deployment, TLS, credentials, and routing;
  it must not infer production approval for VersityGW from this ADR.
- Dependency review must re-check the selected tag, digest, license, supported
  versions, and published advisories before any upgrade.

## Requirement and verification links

| Requirement or invariant                                             | Enforcement point                                     | Required test/evidence                                                       |
| -------------------------------------------------------------------- | ----------------------------------------------------- | ---------------------------------------------------------------------------- |
| Spec 6.4 / DATA-07: private shared storage and opaque keys           | Compose network, bucket initializer, smoke client     | No anonymous access; unique opaque object round trip; exact deletion         |
| Spec 21.1 / OPS-01: local S3-compatible storage plus initialization  | `deploy/compose`, one-shot initializer                | Clean one-command start; idempotent initialization                           |
| Spec 21.2 / OPS-03: no exposed storage credentials or internal ports | Compose networks, secrets, port policy                | Rendered-config and container-inspection policy tests                        |
| Spec 24: dependency, secret, and least-privilege controls            | Digest pins, non-root container, read-only filesystem | Pin/license/secret/policy checks and negative fixtures                       |
| Spec 25.3: later S3 conformance remains provider-neutral             | M1.5 scope boundary                                   | Repository architecture checks find no application adapter or fake selection |

## Compatibility and rollback

No application API, schema, production configuration, or persisted product data
changes. Local data is development-only and may be removed only through the
explicit project-scoped reset command. Rolling back this decision means selecting
another reviewed S3-compatible local image in a superseding ADR, updating its
pins and licenses, and rerunning the same private-bucket and object-operation
contracts. Do not restore the archived MinIO OSS image without resolving its
maintenance, advisory, and license posture.

## Approval

The product owner explicitly approved the MinIO alternative during the M1.5 plan
review and directed implementation to trust that decision. This ADR records that
approval before the local storage implementation is added.
