-- Reuse the replica-safe public-ingress buckets, independently of OAuth setup.
-- No grants, RLS policies, routines or historical migrations change.
ALTER TABLE linex.oauth_rate_limit_buckets
    DROP CONSTRAINT oauth_rate_limit_kind_known,
    ADD CONSTRAINT oauth_rate_limit_kind_known
        CHECK (kind IN ('start', 'callback', 'github_webhook'));
