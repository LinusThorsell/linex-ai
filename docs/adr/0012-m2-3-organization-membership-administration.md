# ADR-0012: Organization membership and audited platform administration

- Status: Accepted
- Date: 2026-09-06
- Deciders: Product owner and implementation owner
- Spec references: Sections 3, 4.1–4.5, 5.1–5.3, 6.7, 8.1, 8.5, 18–20, 24–25
- Work packages: M2.3–M2.6

## Context

M2.3 introduces the tenant root, Owner/Member relationships, user and
organization suspension, and production-accessible cross-tenant administration.
The general authorization kernel, broad tenant repository package, and complete
audit product are owned by M2.4–M2.6, but M2.3 cannot expose unaudited
administration or unprotected tenant rows while waiting for those packages.

The implementation must extend the global PostgreSQL session and verified-email
foundations from ADR-0008 through ADR-0011. It must not encode tenant or admin
authority in sessions, add a database-managed administrator flag, or duplicate
email normalization.

## Decision

M2.3 introduces the following minimum final-format foundations:

- Organization IDs and membership IDs are UUIDv7. Organizations have a mutable,
  non-unique normalized display name, active/suspended state, positive revision,
  UTC timestamps, and creating user. Memberships have one Owner/Member role,
  positive revision, UTC timestamps, and a unique organization/user pair.
- The final Owner is protected inside organization-row-serialized transactions.
  Every membership mutation, including platform administration, obeys the same
  invariant. Membership removal is physical; history remains in append-only
  audit and re-admission creates a new ID.
- Platform authority is re-established for every request from the authenticated
  user's current GitHub numeric ID and a canonical immutable startup allowlist.
  Typed authenticated-user, member, Owner, and platform contexts are created
  only by application authorization functions. Client booleans, names, emails,
  path IDs, and UI state never create authority.
- Exact-email admission reuses one redacted normalized-email value. Admission
  and verified-email snapshot replacement take the same deterministic advisory
  locks for normalized addresses. Zero, multiple, unverified, and suspended
  matches share one nondisclosing failure.
- User suspension, revision update, user-wide session revocation, and audit
  append commit in one PostgreSQL transaction. Authentication, OAuth issuance,
  and rotation check active user state under the existing user lock. Reactivation
  does not issue or revive a session. Organization suspension denies ordinary
  tenant access but preserves global sessions, membership, and other tenants.
- Every M2.3 tenant table has forced RLS from its first migration. A self context
  permits only discovery of the authenticated user's own memberships. A tenant
  context is installed only after membership authorization. Platform-global and
  platform-organization contexts remain distinct; there is no nullable filter,
  raw-pool callback, or boolean bypass.
- M2.3 adds an append-only final-format audit table sufficient for membership
  changes and cross-tenant administration. Required mutation events share the
  authoritative transaction. Cross-tenant reads append and commit before
  protected data is returned. Metadata is typed and bounded and excludes email,
  OAuth/session/CSRF/idempotency values, secrets, source, and request bodies.
- Organization and membership creation require an `Idempotency-Key`. Keys are
  scoped to actor and operation (and organization for tenant operations), bound
  to a deterministic privacy-preserving request fingerprint, and retained for
  24 hours. Replays return the original result; changed requests conflict.
- Mutable API resources use strong `"rev-N"` ETags and require `If-Match` for
  update, delete, suspension, and reactivation. Lists use opaque versioned
  bounded cursors over `(created_at, UUID)`, default 25 and maximum 100.
- Admin and tenant routes are separate. Protected cross-tenant detail/actions
  require a bounded `X-Linex-Admin-Reason`. A diagnostic endpoint exposes only
  the canonical allowlist SHA-256 fingerprint and administrator count.

The allowlist accepts 1–32 unique positive signed-64-bit GitHub IDs in
production, is sorted before fingerprinting, is never logged, and is changed
only by coordinated replica restart. Online suspension rejects self-suspension
and any transition that would leave no other active existing configured
administrator.

Migration 6 fails transactionally if the unreleased organization scaffolding is
nonempty. Migrations 1–5 remain unchanged. Recovery is an operator-inspected
cleanup and forward retry, a forward fix, or a verified restore.

## Alternatives rejected

- Deferring admin APIs until M2.6 would fail M2.3's production administration
  outcome. Implementing the complete audit product now would pull unrelated
  export, deletion, and UI scope forward.
- Deferring RLS to M2.5 would make the first membership/admin release depend on
  application filtering alone.
- A mutable database allowlist, admin boolean, impersonation endpoint, tenant
  session claim, invitation token, or user directory would broaden authority or
  disclosure and is prohibited.
- Offset pagination, last-write-wins, and unscoped idempotency would not satisfy
  the API and concurrency requirements.

## Consequences and follow-up

M2.3 has more transactional and policy machinery than a CRUD-only slice, but
audit, isolation, suspension, and concurrency are correct from first exposure.
M2.4 extends the typed contexts with project capabilities. M2.5 expands the RLS
matrix to later tenant tables. M2.6 extends the same audit rows with the general
query/export and destructive lifecycle product; it does not replace this core.

## Verification

Required evidence includes clean and version-5 upgrade migrations, exact grants
and forced-RLS matrices, pooled-context reuse, numeric-admin adversarial tests,
email normalization/refresh races, duplicate admission, concurrent final-Owner
changes, user suspension races with OAuth/rotation across replicas, multi-org
organization suspension, audit rollback/read-before-return, idempotency replay,
revision/cursor/CSRF contracts, generated-client drift, and accessible keyboard
browser workflows.

## Approval

The product owner approved these package-boundary, product/data, concurrency,
API, RLS, audit, idempotency, and UI decisions in the M2.3 planning discussion
before implementation.
