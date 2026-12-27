-- On top of v1_seed.sql: what v2 keeps in another shape, and what only the archive keeps. The tables
-- are taken from the real v1 schema, with text in place of their enums.
CREATE TABLE event (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    at timestamp with time zone NOT NULL,
    actor_id uuid,
    via text DEFAULT 'mcp' NOT NULL,
    op text NOT NULL,
    entity text NOT NULL,
    entity_id uuid NOT NULL,
    before jsonb,
    after jsonb,
    changes jsonb NOT NULL,
    reverts_id uuid,
    summary text NOT NULL,
    proposed boolean DEFAULT false NOT NULL,
    audience jsonb
);
CREATE TABLE request (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    requester_id uuid NOT NULL,
    owner_id uuid NOT NULL,
    task_id uuid,
    question jsonb NOT NULL,
    deadline timestamp with time zone NOT NULL,
    prompt jsonb,
    approval jsonb,
    action jsonb,
    closed_at timestamp with time zone,
    handoff jsonb,
    stopped_at timestamp with time zone,
    fallback_at timestamp with time zone,
    answer text,
    answered_at timestamp with time zone
);
CREATE TABLE doc_suggestion (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    doc_id uuid NOT NULL,
    author_id uuid NOT NULL,
    recipient_id uuid NOT NULL,
    title text,
    stand_md text,
    agent_notes text,
    body_md text,
    kind doc_kind,
    base jsonb NOT NULL,
    merge_doc_id uuid,
    reason text,
    resolved_at timestamp with time zone,
    resolved_by uuid,
    resolution text
);
CREATE TABLE client (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    name text NOT NULL,
    note text
);
CREATE TABLE session (
    id text NOT NULL,
    token text NOT NULL
);

-- A page an agent wrote as a draft and published on 4 January.
INSERT INTO doc(id,slug,title,body_md,created_by,updated_by,owner_id,draft,kind,aliases,created_at,updated_at,parent_id,verified_at,verified_by,verify_every_days,archived_at) VALUES
  ('40000000-0000-4000-8000-000000000003','plan','Plan','Final text','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001',false,'note','{working-name,shared-name}','2025-01-01Z','2025-01-08Z',
   '40000000-0000-4000-8000-000000000001','2025-01-09Z','10000000-0000-4000-8000-000000000001',30,NULL),
  -- Also begun by an agent, but the log of v1 does not say what happened to it.
  ('40000000-0000-4000-8000-000000000004','unlogged','Unlogged','Now','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001',false,'note','{}','2025-01-01Z','2025-01-08Z',NULL,NULL,NULL,NULL,NULL),
  ('40000000-0000-4000-8000-000000000005','old','Old','Archived','10000000-0000-4000-8000-000000000001','10000000-0000-4000-8000-000000000001','10000000-0000-4000-8000-000000000001',false,'note','{}','2025-01-01Z','2025-01-08Z',
   '40000000-0000-4000-8000-000000000001','2025-01-09Z','10000000-0000-4000-8000-000000000001',NULL,'2025-01-10Z');
UPDATE doc SET parent_id='40000000-0000-4000-8000-000000000001' WHERE slug='geheim';
INSERT INTO doc_version(id,doc_id,title,body_md,actor_id,at) VALUES
  ('41000000-0000-4000-8000-000000000011','40000000-0000-4000-8000-000000000003','Plan','First sketch','10000000-0000-4000-8000-000000000003','2025-01-02Z'),
  ('41000000-0000-4000-8000-000000000012','40000000-0000-4000-8000-000000000003','Plan','Text at release','10000000-0000-4000-8000-000000000003','2025-01-03Z'),
  ('41000000-0000-4000-8000-000000000013','40000000-0000-4000-8000-000000000003','Plan','Final text','10000000-0000-4000-8000-000000000003','2025-01-08Z'),
  ('41000000-0000-4000-8000-000000000021','40000000-0000-4000-8000-000000000004','Unlogged','Before','10000000-0000-4000-8000-000000000003','2025-01-02Z');
INSERT INTO doc_entry(id,created_at,doc_id,at,kind,text,source,review_state,actor_id) VALUES
  ('42000000-0000-4000-8000-000000000011','2025-01-02Z','40000000-0000-4000-8000-000000000003','2025-01-02Z','note','Rough idea','chat','accepted','10000000-0000-4000-8000-000000000003'),
  ('42000000-0000-4000-8000-000000000012','2025-01-05Z','40000000-0000-4000-8000-000000000003','2025-01-05Z','note','Agreed','chat','accepted','10000000-0000-4000-8000-000000000003');
INSERT INTO task(id,num,title,status,creator_id,assignee_id,done_at,created_at,updated_at) VALUES
  ('30000000-0000-4000-8000-000000000008',8,'Finished','done','10000000-0000-4000-8000-000000000001','10000000-0000-4000-8000-000000000001','2025-02-05Z','2025-02-01Z','2025-02-05Z');
UPDATE task SET body='See [[working-name]]' WHERE num=8;
UPDATE comment SET resolved_at='2025-02-03Z',resolved_by='10000000-0000-4000-8000-000000000001' WHERE id='32000000-0000-4000-8000-000000000001';

INSERT INTO event(at,created_at,actor_id,op,entity,entity_id,summary,changes) VALUES
  ('2025-01-01Z','2025-01-01Z','10000000-0000-4000-8000-000000000003','doc.create','doc','40000000-0000-4000-8000-000000000003','Page created',
   '[{"entity":"doc","id":"40000000-0000-4000-8000-000000000003","before":null,"after":{"draft":true,"slug":"working-name","aliases":[]}}]'),
  ('2025-01-02Z','2025-01-02Z','10000000-0000-4000-8000-000000000003','doc.update','doc','40000000-0000-4000-8000-000000000003','Page renamed',
   '[{"entity":"doc","id":"40000000-0000-4000-8000-000000000003","before":{"draft":true,"slug":"working-name"},"after":{"draft":true,"slug":"plan","aliases":["working-name"]}}]'),
  ('2025-01-04Z','2025-01-04Z','10000000-0000-4000-8000-000000000001','doc.verify','doc','40000000-0000-4000-8000-000000000003','Page published',
   '[{"entity":"doc","id":"40000000-0000-4000-8000-000000000003","before":{"draft":true,"slug":"plan"},"after":{"draft":false,"slug":"plan","aliases":["working-name"]}}]'),
  ('2025-01-06Z','2025-01-06Z','10000000-0000-4000-8000-000000000001','doc.update','doc','40000000-0000-4000-8000-000000000003','Name added',
   '[{"entity":"doc","id":"40000000-0000-4000-8000-000000000003","before":{"draft":false,"slug":"plan"},"after":{"draft":false,"slug":"plan","aliases":["working-name","shared-name"]}}]'),
  ('2025-02-05Z','2025-02-05Z','10000000-0000-4000-8000-000000000002','task.update','task','30000000-0000-4000-8000-000000000008','Task done',
   '[{"entity":"task","id":"30000000-0000-4000-8000-000000000008","before":{"status":"doing"},"after":{"status":"done"}}]'),
  ('2025-02-06Z','2025-02-06Z','10000000-0000-4000-8000-000000000001','key.use','key_version','50000000-0000-4000-8000-000000000001','Key read',
   '[{"entity":"key_version","id":"50000000-0000-4000-8000-000000000001","before":null,"after":{"wrapped":"never-copied"}}]');
INSERT INTO request(id,requester_id,owner_id,task_id,question,deadline,answered_at,answer) VALUES
  ('60000000-0000-4000-8000-000000000001','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001','30000000-0000-4000-8000-000000000001',
   '{"question":"Which port?","options":["1","2"],"recommended":"2","reason":"It is free"}',now()+interval '1 day',NULL,NULL),
  ('60000000-0000-4000-8000-000000000002','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001',NULL,
   '{"question":"Too late?"}','2025-01-02Z',NULL,NULL),
  ('60000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001',NULL,
   '{"question":"Answered?"}',now()+interval '1 day','2025-01-02Z','Yes');
INSERT INTO doc_suggestion(id,doc_id,author_id,recipient_id,title,body_md,base,reason,resolved_at) VALUES
  ('61000000-0000-4000-8000-000000000001','40000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001',NULL,'Better text','{"bodyMd":"Final text"}','Clearer',NULL),
  ('61000000-0000-4000-8000-000000000002','40000000-0000-4000-8000-000000000001','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001','New title',NULL,'{"title":"Handbuch"}',NULL,NULL),
  ('61000000-0000-4000-8000-000000000003','40000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001',NULL,'Outdated','{"bodyMd":"Another text"}',NULL,NULL),
  ('61000000-0000-4000-8000-000000000004','40000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000003','10000000-0000-4000-8000-000000000001',NULL,'Decided','{"bodyMd":"Final text"}',NULL,'2025-01-09Z');
INSERT INTO client(id,name,note) VALUES
  ('62000000-0000-4000-8000-000000000001','Client','Signs in with zk_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopq');
INSERT INTO session(id,token) VALUES('s1','never-copied');
