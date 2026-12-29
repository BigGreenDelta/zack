SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Existing issue links and contact revisions stay untouched.
ALTER TABLE contacts
    ADD COLUMN role text,
    ADD COLUMN website text,
    ADD COLUMN next_step text,
    ADD COLUMN next_on date,
    ADD CONSTRAINT contact_details_length CHECK (
        length(role) <= 160 AND length(website) <= 2048 AND length(next_step) <= 500
    ) NOT VALID,
    ADD CONSTRAINT contact_follow_up CHECK (
        CASE WHEN next_step IS NULL THEN next_on IS NULL
             ELSE btrim(next_step) <> '' AND next_id IS NULL END
    ) NOT VALID;

CREATE OR REPLACE FUNCTION zack_index_contact() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    tenant uuid;
    contact uuid;
BEGIN
    IF TG_TABLE_NAME='contact_notes' THEN
        IF TG_OP='DELETE' THEN tenant := OLD.workspace_id; contact := OLD.contact_id;
        ELSE tenant := NEW.workspace_id; contact := NEW.contact_id; END IF;
    ELSIF TG_OP='DELETE' THEN
        tenant := OLD.workspace_id; contact := OLD.id;
        DELETE FROM search_sources WHERE workspace_id=tenant AND kind='contact' AND object_id=contact;
    ELSE
        tenant := NEW.workspace_id; contact := NEW.id;
        INSERT INTO search_sources(workspace_id,kind,object_id,rev) VALUES (tenant,'contact',contact,NEW.rev)
        ON CONFLICT (workspace_id,kind,object_id) DO UPDATE SET rev=EXCLUDED.rev;
    END IF;
    DELETE FROM link_mentions WHERE workspace_id=tenant AND kind='contact' AND object_id=contact;
    INSERT INTO link_mentions SELECT DISTINCT tenant,'contact',contact,name FROM (
        SELECT concat_ws(E'\n',k.company,k.email,k.phone,k.role,k.website,k.next_step) FROM contacts k WHERE k.workspace_id=tenant AND k.id=contact
        UNION ALL SELECT concat_ws(E'\n',n.text,array_to_string(n.attendees,', ')) FROM contact_notes n
            WHERE n.workspace_id=tenant AND n.contact_id=contact AND n.archived_at IS NULL
    ) said(body), zack_mentions(body) name WHERE strpos(body,'[[')>0;
    RETURN NULL;
END $$;
