SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '5min';

-- Customers for the whole team: companies and deals beside the contacts of 0015, what was said with
-- any of them, own fields, pipelines and views. A shared record never points at a private one, the
-- code sees to that, so nobody has to hide an id when it is read.

CREATE TABLE companies (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    creator_id uuid NOT NULL,
    owner_id uuid,
    parent_id uuid CHECK (parent_id <> id),
    scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    name text NOT NULL CHECK (btrim(name) <> '' AND length(name) <= 180),
    domain text CHECK (length(domain) <= 253 AND domain = lower(domain)),
    domains text[] NOT NULL DEFAULT '{}' CHECK (cardinality(domains) <= 20),
    phone text CHECK (length(phone) <= 60),
    website text CHECK (length(website) <= 500),
    linkedin text CHECK (length(linkedin) <= 500),
    industry text CHECK (length(industry) <= 160),
    size integer CHECK (size >= 0),
    address text CHECK (length(address) <= 300),
    zip text CHECK (length(zip) <= 30),
    city text CHECK (length(city) <= 160),
    country text CHECK (length(country) <= 160),
    about text CHECK (length(about) <= 4000),
    lifecycle text CHECK (lifecycle IN ('subscriber','lead','marketing_lead','sales_lead','opportunity','customer','evangelist','other')),
    lead text CHECK (lead IN ('new','open','in_progress','open_deal','unqualified','attempted','connected','bad_timing')),
    labels uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(labels) <= 50),
    fields jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(fields)='object'),
    source text CHECK (length(source) <= 80),
    -- The last thing that happened with them, and the last call, mail or meeting.
    last_at timestamptz,
    contacted_at timestamptz,
    -- The fields that a person wrote. An agent does not replace them without being told.
    by_hand text[] NOT NULL DEFAULT '{}',
    FOREIGN KEY (workspace_id,creator_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,parent_id) REFERENCES companies(workspace_id,id)
);
CREATE INDEX companies_by_name ON companies(workspace_id,lower(name),id);
CREATE INDEX companies_by_domain ON companies(workspace_id,domain) WHERE domain IS NOT NULL;
CREATE INDEX companies_by_parent ON companies(workspace_id,parent_id) WHERE parent_id IS NOT NULL;

-- A contact does not need a project any more, and can belong to several companies. `companies[1]` is
-- the main one. `company` keeps its name for programs that know nothing else.
ALTER TABLE contacts
    -- squawk-ignore ban-drop-not-null -- an older program gets only the contacts of a project
    ALTER COLUMN project_id DROP NOT NULL,
    ADD COLUMN emails text[] NOT NULL DEFAULT '{}' CHECK (cardinality(emails) <= 20),
    ADD COLUMN mobile text CHECK (length(mobile) <= 60),
    ADD COLUMN companies uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(companies) <= 20),
    ADD COLUMN labels uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(labels) <= 50),
    ADD COLUMN linkedin text CHECK (length(linkedin) <= 500),
    ADD COLUMN address text CHECK (length(address) <= 300),
    ADD COLUMN zip text CHECK (length(zip) <= 30),
    ADD COLUMN city text CHECK (length(city) <= 160),
    ADD COLUMN country text CHECK (length(country) <= 160),
    ADD COLUMN lifecycle text CHECK (lifecycle IN ('subscriber','lead','marketing_lead','sales_lead','opportunity','customer','evangelist','other')),
    ADD COLUMN lead text CHECK (lead IN ('new','open','in_progress','open_deal','unqualified','attempted','connected','bad_timing')),
    ADD COLUMN no_mail boolean NOT NULL DEFAULT false,
    ADD COLUMN fields jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(fields)='object'),
    ADD COLUMN source text CHECK (length(source) <= 80),
    ADD COLUMN last_at timestamptz,
    ADD COLUMN contacted_at timestamptz,
    ADD COLUMN by_hand text[] NOT NULL DEFAULT '{}';
CREATE INDEX contacts_by_name ON contacts(workspace_id,lower(name),id);
CREATE INDEX contacts_by_mail ON contacts(workspace_id,lower(email)) WHERE email IS NOT NULL;
CREATE INDEX contacts_by_company ON contacts USING gin(companies) WHERE companies<>'{}';

-- A pipeline is one record with its stages in it: they are only ever read and changed together.
CREATE TABLE crm_pipelines (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    name text NOT NULL CHECK (btrim(name) <> '' AND length(name) <= 180),
    position double precision NOT NULL DEFAULT 0,
    stages jsonb NOT NULL CHECK (jsonb_typeof(stages)='array' AND jsonb_array_length(stages) BETWEEN 3 AND 30),
    goals jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(goals)='array')
);

CREATE TABLE deals (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    creator_id uuid NOT NULL,
    owner_id uuid,
    project_id uuid,
    pipeline_id uuid NOT NULL,
    -- One of the stages of the pipeline, and what that one is: open, won or lost.
    stage_id uuid NOT NULL,
    state text NOT NULL DEFAULT 'open' CHECK (state IN ('open','won','lost')),
    scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('private','workspace')),
    name text NOT NULL CHECK (btrim(name) <> '' AND length(name) <= 180),
    cents bigint,
    currency text NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    close_on date,
    companies uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(companies) <= 50),
    contacts uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(contacts) <= 50),
    priority text CHECK (priority IN ('urgent','high','medium','low','none')),
    kind text CHECK (kind IN ('new','existing')),
    -- squawk-ignore prefer-bigint-over-smallint -- a percentage
    probability smallint CHECK (probability BETWEEN 0 AND 100),
    next text CHECK (length(next) <= 1000),
    about text CHECK (length(about) <= 4000),
    reason text CHECK (length(reason) <= 1000),
    labels uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(labels) <= 50),
    fields jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(fields)='object'),
    source text CHECK (length(source) <= 80),
    position double precision NOT NULL DEFAULT 0,
    stage_since timestamptz NOT NULL DEFAULT now(),
    closed_at timestamptz,
    last_at timestamptz,
    contacted_at timestamptz,
    by_hand text[] NOT NULL DEFAULT '{}',
    CHECK ((state='open') = (closed_at IS NULL)),
    FOREIGN KEY (workspace_id,creator_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,project_id) REFERENCES projects(workspace_id,id),
    FOREIGN KEY (workspace_id,pipeline_id) REFERENCES crm_pipelines(workspace_id,id)
);
CREATE INDEX deals_by_stage ON deals(workspace_id,pipeline_id,stage_id,position,id);
CREATE INDEX deals_by_close ON deals(workspace_id,state,close_on);
CREATE INDEX deals_by_company ON deals USING gin(companies) WHERE companies<>'{}';
CREATE INDEX deals_by_contact ON deals USING gin(contacts) WHERE contacts<>'{}';

-- Every move from stage to stage. Lines are only added, reports count them.
CREATE TABLE deal_moves (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    deal_id uuid NOT NULL,
    from_pipeline uuid,
    from_stage uuid,
    pipeline_id uuid NOT NULL,
    stage_id uuid NOT NULL,
    state text NOT NULL CHECK (state IN ('open','won','lost')),
    at timestamptz NOT NULL DEFAULT now(),
    actor_id uuid,
    -- What the stage does on entering ran for this move. Never for an import.
    acted boolean NOT NULL DEFAULT false,
    FOREIGN KEY (workspace_id,deal_id) REFERENCES deals(workspace_id,id),
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id)
);
CREATE INDEX deal_moves_by_deal ON deal_moves(workspace_id,deal_id,at);
CREATE INDEX deal_moves_by_time ON deal_moves(workspace_id,at);

-- What was said grows into everything that happens with a customer. `contact_id` stays the first
-- contact, for programs that know nothing else, and is in `contacts` as well.
ALTER TABLE contact_notes
    -- squawk-ignore ban-drop-not-null -- an older program gets only the notes of a contact
    ALTER COLUMN contact_id DROP NOT NULL,
    -- squawk-ignore ban-drop-constraint
    DROP CONSTRAINT contact_notes_kind_check,
    ADD CONSTRAINT contact_notes_kind_check CHECK (kind IN ('note','meeting','call','email')) NOT VALID,
    -- squawk-ignore ban-drop-constraint
    DROP CONSTRAINT contact_notes_text_check,
    ADD COLUMN contacts uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(contacts) <= 50),
    ADD COLUMN companies uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(companies) <= 50),
    ADD COLUMN deals uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(deals) <= 50),
    ADD COLUMN title text CHECK (length(title) <= 300),
    ADD COLUMN outcome text CHECK (length(outcome) <= 80),
    ADD COLUMN direction text CHECK (direction IN ('in','out')),
    ADD COLUMN minutes integer CHECK (minutes BETWEEN 0 AND 10000),
    ADD COLUMN sender text CHECK (length(sender) <= 254),
    ADD COLUMN receivers text[] NOT NULL DEFAULT '{}' CHECK (cardinality(receivers) <= 100),
    ADD COLUMN pinned boolean NOT NULL DEFAULT false,
    -- Where it came from. What an import brought is read page by page and never copied to every computer.
    ADD COLUMN source text CHECK (length(source) <= 80),
    ADD CONSTRAINT contact_notes_text_check
        CHECK (length(text) <= 20000 AND (btrim(text) <> '' OR title IS NOT NULL)) NOT VALID;
-- The tables are owned by a role that row security also binds, so it is lifted for the backfill.
ALTER TABLE contact_notes NO FORCE ROW LEVEL SECURITY;
-- The old mention trigger would write across tenants without a workspace context.
-- 0103 rebuilds mentions from the individual notes.
ALTER TABLE contact_notes DISABLE TRIGGER index_contact;
UPDATE contact_notes SET contacts=ARRAY[contact_id] WHERE contacts='{}' AND contact_id IS NOT NULL;
ALTER TABLE contact_notes ENABLE TRIGGER index_contact;
ALTER TABLE contact_notes FORCE ROW LEVEL SECURITY;
ALTER TABLE contact_notes ADD CONSTRAINT contact_notes_about_check
    CHECK (contacts<>'{}' OR companies<>'{}' OR deals<>'{}') NOT VALID;
CREATE INDEX notes_by_contact ON contact_notes USING gin(contacts);
CREATE INDEX notes_by_company ON contact_notes USING gin(companies) WHERE companies<>'{}';
CREATE INDEX notes_by_deal ON contact_notes USING gin(deals) WHERE deals<>'{}';
CREATE INDEX notes_by_time ON contact_notes(workspace_id,at DESC,id DESC);

-- A task with a customer is an ordinary issue.
ALTER TABLE issues
    ADD COLUMN about_contacts uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(about_contacts) <= 50),
    ADD COLUMN about_companies uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(about_companies) <= 50),
    ADD COLUMN about_deals uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(about_deals) <= 50),
    ADD COLUMN task text CHECK (task IN ('todo','call','email')),
    ADD COLUMN due_time text CHECK (due_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$');
CREATE INDEX issues_about_contact ON issues USING gin(about_contacts) WHERE about_contacts<>'{}';
CREATE INDEX issues_about_company ON issues USING gin(about_companies) WHERE about_companies<>'{}';
CREATE INDEX issues_about_deal ON issues USING gin(about_deals) WHERE about_deals<>'{}';

CREATE TABLE crm_fields (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    of text NOT NULL CHECK (of IN ('contact','company','deal')),
    key text NOT NULL CHECK (key ~ '^[a-z][a-z0-9_]{0,79}$'),
    name text NOT NULL CHECK (btrim(name) <> '' AND length(name) <= 180),
    type text NOT NULL CHECK (type IN ('text','long','number','money','percent','date','moment','yesno','choice','choices','mail','phone','link','person')),
    options jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(options)='array'),
    "group" text CHECK (length("group") <= 80),
    required boolean NOT NULL DEFAULT false,
    position double precision NOT NULL DEFAULT 0,
    UNIQUE (workspace_id,of,key)
);

CREATE TABLE crm_views (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    owner_id uuid NOT NULL,
    of text NOT NULL CHECK (of IN ('contact','company','deal','task')),
    name text NOT NULL CHECK (btrim(name) <> '' AND length(name) <= 180),
    layout text NOT NULL DEFAULT 'list' CHECK (layout IN ('list','board')),
    rules jsonb CHECK (jsonb_typeof(rules)='object'),
    columns text[] CHECK (cardinality(columns) <= 50),
    sort jsonb CHECK (jsonb_typeof(sort)='array'),
    pipeline_id uuid,
    position double precision NOT NULL DEFAULT 0,
    visibility text NOT NULL DEFAULT 'private' CHECK (visibility IN ('private','workspace')),
    FOREIGN KEY (workspace_id,owner_id) REFERENCES actors(workspace_id,id),
    FOREIGN KEY (workspace_id,pipeline_id) REFERENCES crm_pipelines(workspace_id,id)
);

CREATE TABLE crm_settings (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    -- The workspace again, so that replicas read it like every other record.
    id uuid NOT NULL CHECK (id=workspace_id),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id,id),
    rev bigint NOT NULL DEFAULT 1 CHECK (rev > 0),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    currency text NOT NULL DEFAULT 'EUR' CHECK (currency ~ '^[A-Z]{3}$'),
    company_by_mail boolean NOT NULL DEFAULT true
);

-- Two records became one. `before` holds what changed, so that it can be taken back.
CREATE TABLE crm_merges (
    workspace_id uuid NOT NULL REFERENCES workspaces(id),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (workspace_id,id),
    of text NOT NULL CHECK (of IN ('contact','company','deal')),
    keep_id uuid NOT NULL,
    gone_id uuid NOT NULL,
    before jsonb NOT NULL CHECK (jsonb_typeof(before)='object'),
    actor_id uuid NOT NULL,
    event_id uuid,
    at timestamptz NOT NULL DEFAULT now(),
    undone_at timestamptz,
    FOREIGN KEY (workspace_id,actor_id) REFERENCES actors(workspace_id,id)
);
CREATE INDEX crm_merges_by_event ON crm_merges(workspace_id,event_id);

DO $$
DECLARE
    t text;
    provision boolean := EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime');
BEGIN
    FOREACH t IN ARRAY ARRAY['companies','deals','deal_moves','crm_pipelines','crm_fields','crm_views','crm_settings','crm_merges'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant ON %I USING (workspace_id=zack_current_workspace()) WITH CHECK (workspace_id=zack_current_workspace())',t);
        IF provision THEN
            EXECUTE format('GRANT SELECT, INSERT, UPDATE ON %I TO zack_runtime',t);
        END IF;
    END LOOP;
END $$;
