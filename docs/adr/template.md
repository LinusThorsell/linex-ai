# ADR-NNNN: Short decision title

- Status: Proposed
- Date: YYYY-MM-DD
- Deciders: Names or roles
- Spec references: Sections X, Y
- Work packages: Mx.y

## Context

Describe the problem, constraints, trust boundaries, and the decision deadline. State which behavior or compatibility surface would be affected and why the choice cannot remain an internal detail.

## Decision drivers

- Relevant security and tenant-isolation invariants
- Determinism, recovery, and auditability requirements
- Operational and compatibility constraints
- Simplicity and cost within v1 scope

## Considered options

### Option A — Name

Summarize the approach, strengths, weaknesses, and security consequences.

### Option B — Name

Summarize the approach, strengths, weaknesses, and security consequences.

## Decision

State the selected option precisely, including boundaries, defaults, and intentionally excluded behavior.

## Consequences

### Positive

- Consequence

### Negative and residual risk

- Consequence or accepted residual risk

### Follow-up

- Migration, rollout, documentation, or monitoring action

## Requirement and verification links

| Requirement or invariant | Enforcement point | Required test/evidence |
|---|---|---|
| Spec section / trace ID | Component or boundary | Test suite, check, or operational proof |

## Compatibility and rollback

Describe persisted/API/provider compatibility, migration needs, rollback or restore procedure, and any irreversible step.

## Approval

Record product-owner approval when this decision changes externally observable policy, weakens a `MUST`, broadens permissions, exposes credentials, makes data public, or changes a role/workflow. Otherwise record normal technical review.
