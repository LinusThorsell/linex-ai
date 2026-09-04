CREATE TABLE linex.users (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL,
    CONSTRAINT users_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    )
);

CREATE TABLE linex.organizations (
    id uuid PRIMARY KEY,
    created_at timestamptz NOT NULL,
    CONSTRAINT organizations_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    )
);

ALTER TABLE linex.organizations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.organizations FORCE ROW LEVEL SECURITY;

REVOKE ALL ON SCHEMA linex FROM PUBLIC;
REVOKE ALL ON TABLE linex.users FROM PUBLIC;
REVOKE ALL ON TABLE linex.organizations FROM PUBLIC;
