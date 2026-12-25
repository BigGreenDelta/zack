-- Old history entries that hold a suggestion or a meeting's proposal naming a
-- project or record that was already gone get the mark new ones get when they
-- are written (acl.names_gone in packages/core/src/acl/install.ts): only those
-- from whom nothing is hidden read them. An entry from when it was still there
-- carries its project and stays as it is. Without the columns there are no
-- rules yet: the first start with them marks every entry.
DO $$ BEGIN
	IF (SELECT count(*) FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'event' AND column_name IN ('acl_refs', 'acl_projects')) < 2 THEN RETURN; END IF;
	CREATE TEMP TABLE named ON COMMIT DROP AS
		WITH side AS MATERIALIZED (
			SELECT e.id AS event, e.created_at, e.acl_refs, e.changes, item->>'entity' AS kind, x FROM event e
			CROSS JOIN LATERAL jsonb_array_elements(e.changes) item CROSS JOIN LATERAL (VALUES (item->'before'), (item->'after')) sides(x)
			WHERE (e.changes @> '[{"entity": "portfolio_suggestion"}]' OR e.changes @> '[{"entity": "meeting_proposal"}]')
				AND e.acl_projects IS NOT NULL AND NOT e.acl_projects @> '{00000000-0000-0000-0000-000000000000}'
		), name AS (
			SELECT DISTINCT event, created_at, acl_refs, changes, CASE WHEN v.key = 'project' THEN 'project:' || regexp_replace(v.value, '^project:', '') ELSE v.value END AS name
			FROM side CROSS JOIN LATERAL jsonb_path_query(CASE kind WHEN 'meeting_proposal' THEN jsonb_build_array(x->'payload') WHEN 'portfolio_suggestion' THEN jsonb_build_array(x->'input', x->'base') END, 'strict $.**') o
			CROSS JOIN LATERAL jsonb_each_text(CASE jsonb_typeof(o) WHEN 'object' THEN o ELSE '{}' END) v
			WHERE v.key IN ('id', 'taskId', 'projectId', 'project', 'contactId', 'assetId', 'of') AND v.value IS NOT NULL
		)
		SELECT *, substring(name FROM '([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$')::uuid AS id FROM name;
	CREATE TEMP TABLE address ON COMMIT DROP AS
		SELECT 'project:' || slug AS name, id FROM project
		UNION SELECT 'project:' || (x->>'slug'), (item->>'id')::uuid FROM event e
			CROSS JOIN LATERAL jsonb_array_elements(e.changes) item CROSS JOIN LATERAL (VALUES (item->'before'), (item->'after')) sides(x)
			WHERE EXISTS (SELECT 1 FROM named) AND e.changes @> '[{"entity": "project"}]' AND item->>'entity' = 'project' AND x->>'slug' IS NOT NULL;
	UPDATE event e SET acl_projects = e.acl_projects || '{00000000-0000-0000-0000-000000000000}'::uuid[] WHERE e.id IN (
		SELECT n.event FROM named n WHERE CASE WHEN n.name LIKE 'project:%'
			THEN NOT EXISTS (SELECT 1 FROM address a WHERE a.name = n.name AND a.id = ANY (n.acl_refs))
			-- Gone before this entry: the last entry about it until then deleted it.
			ELSE n.id IS NULL OR NOT n.changes @> jsonb_build_array(jsonb_build_object('id', n.id)) AND (
				SELECT item->'after' = 'null' FROM event b CROSS JOIN LATERAL jsonb_array_elements(b.changes) item
				WHERE b.acl_refs @> ARRAY[n.id] AND b.created_at < n.created_at AND item->>'id' = n.id::text
				ORDER BY b.created_at DESC LIMIT 1) END);
	-- A card that tells of such an entry.
	UPDATE event e SET acl_projects = e.acl_projects || '{00000000-0000-0000-0000-000000000000}'::uuid[]
		WHERE e.changes @> '[{"entity": "inbox_item"}]' AND NOT e.acl_projects @> '{00000000-0000-0000-0000-000000000000}' AND EXISTS (
			SELECT 1 FROM jsonb_array_elements(e.changes) item CROSS JOIN LATERAL (VALUES (item->'before'), (item->'after')) sides(x)
			JOIN event told ON told.id = (x->'meta'->>'eventId')::uuid
			WHERE item->>'entity' = 'inbox_item' AND told.acl_projects @> '{00000000-0000-0000-0000-000000000000}');
END $$;
