-- Minimal extended schema alongside the two people and owned agent in v1_seed.
CREATE TABLE ours_group_member(group_id uuid, actor_id uuid);
CREATE TABLE ours_group_project(group_id uuid, project_id uuid, level text);
CREATE TABLE ours_agent_set(agent_id uuid);
CREATE TABLE ours_agent_project(agent_id uuid, project_id uuid, level text);
CREATE TABLE ours_token_limit(token_id uuid);
INSERT INTO ours_group_project
    SELECT '00000000-0000-4000-8000-000000000005',id,'edit' FROM project;
CREATE TABLE ours_chore (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), subject jsonb, state text, urgent boolean,
    reason text, finished_at timestamptz, request jsonb, answer jsonb
);
CREATE TABLE source (
    id uuid PRIMARY KEY, created_at timestamptz DEFAULT '2025-02-01Z', created_by uuid,
    kind text, title text, text text, meta jsonb, occurred_at timestamptz DEFAULT '2025-02-01Z'
);
CREATE TABLE meeting (id uuid PRIMARY KEY, source_id uuid, owner_id uuid, shared_at timestamptz);
INSERT INTO actor(id,kind,handle,name) VALUES
    ('10000000-0000-4000-8000-000000000005','agent','bot','Orphan');
-- Two owners share a session name. Part 1 has the actual CLI header.
INSERT INTO source(id,created_by,kind,title,text,meta)
SELECT md5(n::text)::uuid, a.id, 'transcript', 'Save '||n,
    CASE n WHEN 1 THEN E'Chat: Tests\nFrom: Claude Code, session same, folder drafts\nCovers: 2025-01-01 12:01 to 2025-01-01 12:02 UTC, 2 messages\n\n---\n\n  Exact text\r\n'
           WHEN 2 THEN repeat('雪',1999999)||'!'
           ELSE 'Transcript '||n END,
    jsonb_build_object('origin','fast-save','session',CASE WHEN n IN (1,2,1500) THEN 'same' ELSE 'save-'||n END,
       'part',CASE n WHEN 2 THEN 2 ELSE 1 END, 'note','Keep this',
       'app',CASE WHEN n=1 THEN NULL WHEN n%2=0 THEN 'Codex' ELSE 'Claude Code' END,
       'awaitingIntake',n=2)
FROM generate_series(1,1500) n JOIN actor a ON a.handle=CASE WHEN n=1500 THEN 'bob' ELSE 'ada-agent' END;

INSERT INTO ours_chore(subject,state,urgent,reason,finished_at,request)
SELECT jsonb_build_object('kind','file','source',md5(n::text)::uuid,'person',a.id,'part',17),
       CASE n%4 WHEN 2 THEN 'leased' WHEN 3 THEN 'failed' ELSE 'done' END, n=1,
       CASE WHEN n%4=3 THEN 'timeout' END, CASE WHEN n%4<>2 THEN '2025-02-02Z'::timestamptz END,
       CASE WHEN n=6 THEN '{"data":"private fragment"}'::jsonb END
FROM generate_series(1,1499) n JOIN actor a ON a.handle='ada' WHERE n<>2;

INSERT INTO doc_entry(doc_id,at,kind,text,source,actor_id)
SELECT id,'2025-02-02Z','note','Fact '||n,'source:'||md5(n::text)::uuid,created_by
FROM doc CROSS JOIN generate_series(1,1500,4) n WHERE slug='handbuch';
INSERT INTO doc_entry(doc_id,at,text,source,source_ref,review_state,actor_id)
SELECT id,'2025-02-02Z','Pending','Earlier','source:'||md5('1')::uuid,'pending',created_by
FROM doc WHERE slug='geheim';

-- A video, a shared document, a linked meeting, two uncertain owners and two broken rows.
INSERT INTO source(id,created_by,kind,title,text,meta)
SELECT md5(n::text)::uuid,a.id,CASE WHEN n=1502 THEN 'manual' ELSE 'transcript' END,
       'Other '||n, 'Archive '||n,
       jsonb_build_object('origin',CASE WHEN n=1501 THEN 'video' ELSE 'fast-save' END,
          'session',CASE WHEN n=1507 THEN '' ELSE 'other' END,'part',CASE WHEN n=1506 THEN -1 ELSE 1 END)
FROM generate_series(1501,1507) n JOIN actor a ON a.handle=CASE WHEN n=1504 THEN 'bot' ELSE 'ada' END;
INSERT INTO meeting SELECT gen_random_uuid(),md5('1503')::uuid,id,now() FROM actor WHERE handle='bob';
INSERT INTO ours_chore(subject,state)
SELECT jsonb_build_object('kind','file','source',md5(n::text)::uuid,'person',a.id),'waiting'
FROM generate_series(1501,1505) n JOIN actor a ON a.handle=CASE WHEN n=1505 THEN 'bob' ELSE 'ada' END;
