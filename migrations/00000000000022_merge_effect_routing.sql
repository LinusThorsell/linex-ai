-- ADR-0034. Preserve effect identity and route by kind without exposing payloads.
ALTER TABLE linex.provider_effects DROP CONSTRAINT provider_effects_check8;
ALTER TABLE linex.provider_effects ADD CONSTRAINT provider_effects_confirmed_identity CHECK (
    disposition <> 'succeeded' OR (
        NOT send_pending AND (
            (kind = 'merge_pull_request' AND action_id IS NOT NULL AND comment_id IS NULL)
            OR (kind <> 'merge_pull_request' AND comment_id IS NOT NULL)
        )
    )
);
ALTER TABLE linex.provider_effects ADD CONSTRAINT provider_effects_route_kind
    UNIQUE (organization_id,id,kind);

ALTER TABLE linex.provider_effect_dispatch ADD COLUMN kind text;
ALTER TABLE linex.provider_effects NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_effect_dispatch NO FORCE ROW LEVEL SECURITY;
UPDATE linex.provider_effect_dispatch route SET kind = effect.kind
FROM linex.provider_effects effect
WHERE (effect.organization_id,effect.id) = (route.organization_id,route.effect_id);
ALTER TABLE linex.provider_effects FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_effect_dispatch FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_effect_dispatch ALTER COLUMN kind SET NOT NULL;
ALTER TABLE linex.provider_effect_dispatch ADD CONSTRAINT provider_effect_dispatch_kind_binding
    FOREIGN KEY (organization_id,effect_id,kind) REFERENCES linex.provider_effects (organization_id,id,kind);

DROP INDEX linex.provider_effect_dispatch_due;
CREATE INDEX provider_effect_dispatch_due ON linex.provider_effect_dispatch (kind,due_at,effect_id)
    WHERE due_at IS NOT NULL;
