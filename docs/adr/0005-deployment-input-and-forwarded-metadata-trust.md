# ADR-0005: Deployment input and forwarded metadata trust

- Status: Accepted
- Date: 2026-09-04
- Deciders: Linex maintainers
- Spec references: Sections 18, 21.1, 21.3, 23–24
- Work packages: M1.3, M1.4, M2.2

## Context

M1.3 validates configuration that later database and session packages will consume and establishes the request-origin metadata boundary used by later authorization, audit, and browser-security controls. Syntactically valid inputs can still be insecure: PostgreSQL URLs can select downgradeable TLS modes, multiple proxy CIDRs can combine into a wildcard, forwarding elements can mix caller-controlled and trusted metadata, a cookie domain can be invalid for the response origin, and special files can block before their type is checked.

These behaviors affect credential confidentiality and request authority. They must fail closed before later packages rely on them, without enabling a database, session, or provider implementation in M1.3.

## Decision drivers

- Production database credentials and data must use authenticated TLS.
- Only metadata supplied at the explicitly trusted proxy boundary may become authoritative.
- Equivalent wildcard proxy policies must be rejected regardless of textual representation.
- Browser cookie configuration must be usable and narrowly scoped for every relevant origin.
- Deployment secret reads must reject non-regular inputs and have aggregate as well as per-file bounds.
- Development and test environments must retain local, non-TLS database support.

## Considered options

### Option A — Validate only individual strings and trust conventional proxy behavior

Keep URL validation syntactic, reject only literal `/0` CIDRs, accept a scheme found anywhere in a forwarding chain, and leave cookie/file behavior to later adapters or deployment documentation. This is simple but makes security depend on implicit driver, proxy, browser, and filesystem behavior.

### Option B — Establish fail-closed semantic boundaries in M1.3

Require the secure production database mode now, validate the aggregate proxy policy, bind scheme authority to the trusted edge element, validate cookie domains against both origins, and bound regular-file reads before later packages consume these types. This makes some previously accepted configurations invalid but keeps the trust rules explicit and testable.

## Decision

Select Option B.

- Production runtime and migration PostgreSQL URLs must contain exactly one `sslmode=verify-full`. Development and test may use other modes for local infrastructure. M1.4 must preserve this validated mode when constructing database connections.
- Trusted-proxy CIDRs remain canonical and unique. Their normalized union must not cover an entire IPv4 or IPv6 address family.
- The immediate socket peer must be trusted before any forwarding metadata is parsed. For RFC `Forwarded`, only `proto` on the rightmost element appended by that edge peer is authoritative; an absent edge `proto` yields no forwarded scheme. For legacy headers, a present `X-Forwarded-Proto` list must have exactly one valid scheme per `X-Forwarded-For` hop, and only the final scheme is authoritative. RFC and legacy representations must still agree when both are present.
- A configured session cookie domain must exactly equal both the Manager public host and UI host. Absence remains the recommended host-only default.
- Filesystem secret inputs are checked as regular files before opening and checked again after opening. Each file retains its 64 KiB bound. Previous encryption keys are limited to 32 entries and 64 KiB in aggregate.

This decision does not add database connections, session behavior, provider calls, or authorization based on request metadata in M1.3.

## Consequences

### Positive

- Production database connections cannot be configured to downgrade or skip peer/hostname verification.
- Split CIDR encodings cannot bypass wildcard rejection.
- An untrusted earlier forwarding element cannot define the authoritative request scheme.
- Invalid cookie topologies and ordinary blocking special-file inputs fail during configuration loading.
- Key rotation configuration has a deterministic startup memory/read bound.

### Negative and residual risk

- Production PostgreSQL deployments must provide a trust chain and hostname compatible with `verify-full`.
- Legacy multi-hop proxies must emit aligned `X-Forwarded-For` and `X-Forwarded-Proto` lists or omit the scheme.
- Filesystem path inspection and open are separate standard-library operations. Deployment operators must keep secret directories non-writable by untrusted users; the post-open type check prevents consuming a replaced non-regular object but cannot make a hostile directory race-free.
- A deliberately broad proxy range that does not cover an entire address family remains possible and must be limited operationally to provider-published ranges.

### Follow-up

- M1.4 must contract-test that its runtime and migration database adapters preserve verified TLS and hostname validation.
- M2.2 must consume only normalized `RequestMetadata` and retain host-only cookies unless its reviewed topology requires the configured shared host.
- Deployment examples must document trusted-edge header overwrite/append behavior before a public proxy profile is introduced.

## Requirement and verification links

| Requirement or invariant                               | Enforcement point                             | Required test/evidence                                                                  |
| ------------------------------------------------------ | --------------------------------------------- | --------------------------------------------------------------------------------------- |
| OPS-01/SEC-01: secure production TLS and configuration | Manager database URL validation               | Runtime/migration tables covering missing, downgradeable, duplicate, and verified modes |
| SEC-01: spoof-resistant trusted-proxy handling         | CIDR aggregation and request metadata parsing | Split-wildcard IPv4/IPv6 and attacker-prefix forwarding tests                           |
| AUTH-03/SEC-01: secure narrowly scoped cookies         | Session configuration validation              | Manager/UI origin compatibility and `__Host-` tests                                     |
| OPS-01/T22: bounded secret inputs                      | Filesystem reader and previous-key loader     | FIFO/non-regular, per-file, entry-count, and aggregate-size tests                       |

## Compatibility and rollback

There is no persisted-data or public-API migration. Deployments using a newly rejected configuration must correct the database trust mode, proxy header contract, proxy CIDR set, or cookie topology before upgrading. A rollback can restore the prior binary because no state is rewritten, but it would reintroduce the unsafe acceptance paths.

## Approval

Normal technical review applies. This decision tightens existing normative TLS, proxy, cookie, and bounded-input requirements; it does not broaden permissions, expose credentials, make data public, or change a product role or workflow.
