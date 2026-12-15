# ADR-0042 — Stage environment and Supervisor output boundary

- Status: Implementation decision within the approved v1 specification
- Work package: M5.6
- Spec references: §§5.1, 12.2, 14.4, 15.3, 16, 25
- Extends: ADR-0002 and ADR-0040

## Decision

Bind each request to one stage. The Manager-side admission port requires the
current worker generation identity and an execution capability with the
`environment_stage` audience. M6.4 must fence both proofs through the
admission transaction, including expiry and rotation without assignment
replacement. PostgreSQL already serializes stage admission and project secret
revocation under the organization lock and rechecks the exact assignment and
immutable pins. M5.6 installs no production verifier or worker route.

The trusted Supervisor lets the admission result go only to its matching
execution and stage. It requests a fresh admission for each launch and
constructs an unprivileged child's environment from an explicit baseline and
the admitted bindings. Approved names override the corresponding baseline
names. No project environment file or argument substitution participates.
The committed `secret.use_admitted` audit is the release point and contains
metadata only. A successful OS spawn yields a distinct local launch receipt.
A refused or failed spawn never yields that receipt. The Supervisor lifecycle
and durable launch reporting belong to M7.3/M7.5.

Output enters the Supervisor as untrusted bytes. The local process adapter
bounds and holds each logical stream until it can redact the complete stream.
Both stdout and stderr are independent. Text uses raw UTF-8 bytes, standard
and URL-safe Base64 with and without padding, upper- and lowercase hex,
fully percent-encoded bytes in both cases, URI component percent encoding
(with upper- or lowercase hex and form-style plus), and JSON string escaping
without the outer quotes. Matching chooses the earliest position, then
longest match, then lexicographically smallest environment name. Empty values
are delivered without becoming patterns. A second scan checks the result for
known patterns, including ones introduced by replacement markers. Oversize,
invalid UTF-8 or unsanitizable text is suppressed with a typed reason.
Artifact source paths with a match are rejected because a modified path
cannot authorize file lookup; object keys remain opaque. M7.5 must preserve
the same policy before exporting or persisting handled text and retain its
own output ordering, deadlines and limits.

Redaction patterns and raw capture buffers are execution-local and released
at teardown. They are never diagnostic fields. The OS and process launcher
can hold temporary environment copies. Repository code, Codex and their
descendants can read, persist or exfiltrate environment values. Encodings,
fragments across separate streams, binary content and output outside Linex
can evade this defense. Redaction does not authorize artifact publication.

## Alternatives and verification

Cache a decrypted execution bundle, inherit the Supervisor environment, or
interpolate secrets into script text. Each would enlarge the exposure window
or give a stage values outside its grant. Sanitizing chunks independently
would leak matches straddling a read boundary. Passing unrecognized or
oversize data through would make redaction optional at precisely that
boundary. Keeping complete but bounded streams makes fail-closed handling
possible without implementing the durable pipeline in M5.6.

Use real PostgreSQL pools to demonstrate revocation ordering and a real
unprivileged subprocess to demonstrate delivery, launch and output handling.
Unit contracts cover proof and scope rejection, encodings, limits and
suppression. Browser projections and stage warnings stay on the existing
settings surface. There is no migration or change to the public API.
