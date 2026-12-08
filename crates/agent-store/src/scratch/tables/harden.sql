-- What an agent's own role may reach, set once a store has scratch tables (and again when this
-- file changes). The store's connection is a superuser; each session's statements run on a
-- connection logged in as that session's role, which is granted nothing but the use of its own
-- schema and creating in it (the store owns the schema).

-- The database: no one but the store connects or makes temporary tables, unless granted.
DO $$
BEGIN
    EXECUTE format('REVOKE ALL ON DATABASE %I FROM PUBLIC', current_database());
END
$$;

-- The store's own tables stay the store's. The schema stays usable, so the vector type and its
-- operators can be used in an agent's own tables.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA public FROM PUBLIC;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA public FROM PUBLIC;
REVOKE ALL ON FUNCTION public.notify_agent_event() FROM PUBLIC;

-- No code of an agent's own: without a language, no function, procedure or DO block, so
-- nothing it writes runs as another session reading its tables.
REVOKE USAGE ON LANGUAGE plpgsql FROM PUBLIC;
REVOKE USAGE ON LANGUAGE sql FROM PUBLIC;

-- Nothing kept outside its schema (large objects aren't counted in its size), and no message
-- to the window's listeners pretending to be the store's.
REVOKE EXECUTE ON FUNCTION pg_catalog.lo_creat(integer), pg_catalog.lo_create(oid),
    pg_catalog.lo_from_bytea(oid, bytea), pg_catalog.lo_import(text), pg_catalog.lo_import(text, oid),
    pg_catalog.lo_export(oid, text), pg_catalog.pg_notify(text, text) FROM PUBLIC;

-- What could run code as another role, or reach past the session's schema, is refused for
-- every role but a superuser, whatever privileges it gained.
CREATE OR REPLACE FUNCTION public.agent_tables_refuse() RETURNS event_trigger
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    IF NOT coalesce((SELECT rolsuper FROM pg_catalog.pg_roles WHERE rolname = session_user), false) THEN
        RAISE EXCEPTION '% isn''t available to agents', tg_tag USING ERRCODE = '42501';
    END IF;
END
$$;
REVOKE ALL ON FUNCTION public.agent_tables_refuse() FROM PUBLIC;

-- Made again each time this file is applied, so a store hardened by an older one gets the
-- current list. COMMENT and SECURITY LABEL keep text in the catalogue, which every session reads.
DROP EVENT TRIGGER IF EXISTS agent_tables_refuse;
CREATE EVENT TRIGGER agent_tables_refuse ON ddl_command_start
    WHEN TAG IN ('CREATE RULE', 'CREATE FUNCTION', 'CREATE PROCEDURE', 'CREATE AGGREGATE',
        'CREATE OPERATOR', 'CREATE OPERATOR CLASS', 'CREATE OPERATOR FAMILY', 'CREATE POLICY',
        'ALTER POLICY', 'CREATE CAST', 'CREATE CONVERSION', 'CREATE LANGUAGE', 'CREATE TRANSFORM',
        'CREATE ACCESS METHOD', 'CREATE PUBLICATION', 'CREATE SUBSCRIPTION', 'CREATE SERVER',
        'CREATE FOREIGN TABLE', 'CREATE USER MAPPING', 'CREATE EXTENSION', 'CREATE SCHEMA',
        'COMMENT', 'SECURITY LABEL')
    EXECUTE FUNCTION public.agent_tables_refuse();

-- The statistics views and functions count every table's rows (the store's own included) and
-- show other connections' work: they stay the store's.
DO $$
DECLARE
    r record;
BEGIN
    FOR r IN SELECT c.oid::pg_catalog.regclass AS name FROM pg_catalog.pg_class c
        WHERE c.relnamespace = 'pg_catalog'::pg_catalog.regnamespace AND c.relkind = 'v'
            AND (c.relname LIKE 'pg\_stat\_%' OR c.relname LIKE 'pg\_statio\_%')
    LOOP
        EXECUTE pg_catalog.format('REVOKE ALL ON %s FROM PUBLIC', r.name);
    END LOOP;
    FOR r IN SELECT p.oid::pg_catalog.regprocedure AS name FROM pg_catalog.pg_proc p
        WHERE p.pronamespace = 'pg_catalog'::pg_catalog.regnamespace AND p.proname LIKE 'pg\_stat\_get\_%'
    LOOP
        EXECUTE pg_catalog.format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', r.name);
    END LOOP;
END
$$;

-- Bring one role's access to other sessions' schemas to what has been shared with its session:
-- usage of a schema only while something in it is shared with it (directly, or with a
-- conversation it is an active member of), and of that schema's tables only those shared, to
-- read. Anything else, whoever granted it, is taken back first.
CREATE OR REPLACE FUNCTION public.agent_tables_sync(caller bigint) RETURNS void
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
DECLARE
    member name := 'mc_agent_' || caller;
    r record;
BEGIN
    FOR r IN
        WITH visible AS (
            SELECT s.session_id, s.table_name FROM public.agent_table_shares s
            WHERE s.session_id <> caller AND (s.grantee_session = caller OR s.grantee_conversation IN
                (SELECT m.conversation FROM public.agent_conversation_members m WHERE m.session_id = caller AND m.active)))
        SELECT n.nspname AS schema, c.relname AS name, c.oid AS rel, c.relkind AS kind,
            EXISTS (SELECT 1 FROM visible v WHERE n.nspname = 'mc_agent_' || v.session_id AND v.table_name = c.relname)
                AND c.relkind IN ('r', 'p', 'v', 'm') AS wanted
        FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname ~ '^mc_agent_[0-9]+$' AND n.nspname <> member AND c.relkind IN ('r', 'p', 'v', 'm', 'f', 'S')
    LOOP
        IF r.kind = 'S' THEN
            IF has_sequence_privilege(member, r.rel, 'USAGE,SELECT,UPDATE') THEN
                EXECUTE format('REVOKE ALL ON SEQUENCE %I.%I FROM PUBLIC, %I CASCADE', r.schema, r.name, member);
            END IF;
        ELSIF r.wanted THEN
            IF has_table_privilege(member, r.rel, 'INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER')
                OR has_any_column_privilege(member, r.rel, 'INSERT,UPDATE,REFERENCES')
                OR NOT has_table_privilege(member, r.rel, 'SELECT') THEN
                EXECUTE format('REVOKE ALL ON TABLE %I.%I FROM PUBLIC, %I CASCADE', r.schema, r.name, member);
                EXECUTE format('GRANT SELECT ON TABLE %I.%I TO %I', r.schema, r.name, member);
            END IF;
        ELSIF has_table_privilege(member, r.rel, 'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER')
            OR has_any_column_privilege(member, r.rel, 'SELECT,INSERT,UPDATE,REFERENCES') THEN
            EXECUTE format('REVOKE ALL ON TABLE %I.%I FROM PUBLIC, %I CASCADE', r.schema, r.name, member);
        END IF;
    END LOOP;
    FOR r IN
        SELECT n.nspname AS schema, has_schema_privilege(member, n.oid, 'USAGE') AS has,
            EXISTS (SELECT 1 FROM public.agent_table_shares s
                WHERE n.nspname = 'mc_agent_' || s.session_id AND s.session_id <> caller
                    AND (s.grantee_session = caller OR s.grantee_conversation IN
                        (SELECT m.conversation FROM public.agent_conversation_members m WHERE m.session_id = caller AND m.active))) AS wanted
        FROM pg_namespace n WHERE n.nspname ~ '^mc_agent_[0-9]+$' AND n.nspname <> member
    LOOP
        IF r.wanted AND NOT r.has THEN
            EXECUTE format('GRANT USAGE ON SCHEMA %I TO %I', r.schema, member);
        ELSIF r.has AND NOT r.wanted THEN
            EXECUTE format('REVOKE ALL ON SCHEMA %I FROM PUBLIC, %I CASCADE', r.schema, member);
        END IF;
    END LOOP;
END
$$;
REVOKE ALL ON FUNCTION public.agent_tables_sync(bigint) FROM PUBLIC;
-- The mark this file was applied by; access.rs applies it again when the mark differs.
COMMENT ON FUNCTION public.agent_tables_sync(bigint) IS 'mailcraft-agent-tables-2';
