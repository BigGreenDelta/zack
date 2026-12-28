-- Run on an empty database after both v1 migration chains. Uses the real
-- reservation triggers, including a rename, an inherited prefix and a move.
BEGIN;
CREATE FUNCTION pg_temp.sample(kind int, n int) RETURNS uuid LANGUAGE SQL IMMUTABLE AS $$
    SELECT (lpad(kind::text,8,'0') || '-0000-4000-8000-' || lpad(n::text,12,'0'))::uuid
$$;
INSERT INTO "user"(id,name,email) VALUES ('one','Owner','owner@example.test');
INSERT INTO actor(id,kind,handle,name,user_id,role) VALUES
    (pg_temp.sample(1,1),'human','owner','Owner','one','owner');
INSERT INTO actor(id,kind,handle,name,owner_id)
    SELECT pg_temp.sample(1,n),'agent','agent-'||n,'Agent '||n,
        CASE WHEN n<5 THEN pg_temp.sample(1,1) END FROM generate_series(2,5) n;
UPDATE actor SET handle='new-agent' WHERE id=pg_temp.sample(1,2);
INSERT INTO oauth_client(id,client_id,redirect_uris)
    SELECT n::text,'client-'||n,'{}' FROM generate_series(2,4) n;
INSERT INTO agent_connection(id,client_id,owner_id,agent_id,scopes)
    SELECT pg_temp.sample(2,n),'client-'||n,pg_temp.sample(1,1),pg_temp.sample(1,n),'{read}'
    FROM generate_series(2,4) n;
INSERT INTO ours_connection_cli SELECT id,'1' FROM agent_connection;
INSERT INTO ours_sign_in_name SELECT id,'Example' FROM agent_connection;
INSERT INTO project(id,slug,name,tier,parent_id)
    SELECT pg_temp.sample(3,n),'project-'||n,'Project '||n,'firma',
        CASE WHEN n>2 THEN pg_temp.sample(3,1) END FROM generate_series(1,8) n;
INSERT INTO ours_group(name) VALUES ('Team'),('Guests');
INSERT INTO ours_group_member SELECT id,pg_temp.sample(1,1) FROM ours_group WHERE name='Team';
INSERT INTO ours_group_project SELECT id,pg_temp.sample(3,n),'view'
    FROM ours_group,generate_series(1,2) n WHERE name='Everyone';
INSERT INTO ours_project_prefix(project_id,prefix)
    SELECT pg_temp.sample(3,n),'P'||n FROM generate_series(1,7) n;
INSERT INTO task(id,num,title,project_id,status,creator_id)
    SELECT pg_temp.sample(4,n),n,'Example '||n,
        CASE WHEN n<454 THEN pg_temp.sample(3,1+(n-1)%8) END,'todo',pg_temp.sample(1,1)
    FROM generate_series(1,454) n ORDER BY n;
UPDATE ours_project_prefix SET prefix='ALPHA' WHERE project_id=pg_temp.sample(3,1);
UPDATE task SET project_id=pg_temp.sample(3,2) WHERE num=1;
INSERT INTO task_link(from_id,to_id,kind,created_by)
    SELECT pg_temp.sample(4,n),pg_temp.sample(4,n+1),'relates',pg_temp.sample(1,1)
    FROM generate_series(1,8) n;
INSERT INTO comment(task_id,author_id,body,edited_at)
    SELECT pg_temp.sample(4,1+(n-1)%454),pg_temp.sample(1,1),'Comment '||n,
        CASE WHEN n=1 THEN now() END FROM generate_series(1,466) n;
WITH picture AS (SELECT decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a1O0AAAAASUVORK5CYII=','base64') AS bytes)
INSERT INTO file(id,name,mime,size,data,created_by)
    SELECT pg_temp.sample(5,n),'example-'||n||'.png','image/png',octet_length(bytes),bytes,pg_temp.sample(1,1)
    FROM picture,generate_series(1,30) n;
INSERT INTO doc(id,slug,title,body_md,created_by,updated_by,owner_id,project_id,parent_id)
    SELECT pg_temp.sample(6,n),'page-'||n,'Page '||n,
        CASE WHEN n<=98 THEN '![image](/api/v1/files/'||pg_temp.sample(5,1+(n-1)%30)||')'
            ELSE 'Page body '||n END,
        pg_temp.sample(1,1),pg_temp.sample(1,1),pg_temp.sample(1,1),pg_temp.sample(3,1),
        CASE WHEN n>1 THEN pg_temp.sample(6,1) END
    FROM generate_series(1,1433) n;
INSERT INTO ours_file_ref SELECT pg_temp.sample(5,1+(n-1)%30),'doc',pg_temp.sample(6,n)
    FROM generate_series(1,98) n;
INSERT INTO doc_version(doc_id,actor_id,title,body_md,at)
    SELECT pg_temp.sample(6,1+(n-1)%1433),pg_temp.sample(1,1),'Old','Version '||n,
        now() - (5000-n) * interval '1 second' FROM generate_series(1,4238) n;
INSERT INTO doc_entry(doc_id,actor_id,at,text,source)
    SELECT pg_temp.sample(6,n),pg_temp.sample(1,1),now(),'Fact '||n,'chat' FROM generate_series(1,426) n;
INSERT INTO doc_pin(actor_id,doc_id) SELECT pg_temp.sample(1,1),pg_temp.sample(6,n) FROM generate_series(1,2) n;
INSERT INTO doc_link(from_doc_id,target_kind,raw_target)
    SELECT pg_temp.sample(6,n),'doc','page-1' FROM generate_series(2,65) n;
INSERT INTO doc_suggestion(doc_id,author_id,recipient_id,base,title)
    SELECT pg_temp.sample(6,n),pg_temp.sample(1,2),pg_temp.sample(1,1),'{}','Suggestion '||n
    FROM generate_series(1,4) n;
INSERT INTO memory_import(actor_id,label,stats)
    SELECT pg_temp.sample(1,1),'Import '||n,'{}' FROM generate_series(1,29) n;
INSERT INTO source(id,kind,title,text,occurred_at,created_by,status)
    SELECT pg_temp.sample(7,n),'transcript','Chat '||n,'Saved text '||n,now(),pg_temp.sample(1,1),'ready'
    FROM generate_series(1,27) n;
INSERT INTO ours_chore(job,subject,projects,state,answer)
    SELECT 'file',jsonb_build_object('source',pg_temp.sample(7,n)),'{}','done','{"result":"filed"}'
    FROM generate_series(1,32) n;
INSERT INTO ours_chore_access(agent_id,person_id,kind,card_id)
    VALUES (pg_temp.sample(1,2),pg_temp.sample(1,1),'view',gen_random_uuid());
INSERT INTO ours_chore_agent(agent_id) SELECT agent_id FROM agent_connection;
INSERT INTO ours_chore_pick(agent_id,position) VALUES (pg_temp.sample(1,2),1);
INSERT INTO ours_line(token_hash,made_at) VALUES ('unused',now());
INSERT INTO ours_line_agent SELECT agent_id,now(),now(),gen_random_uuid() FROM agent_connection;
INSERT INTO ours_telegram_link(linked_at,chat_id,actor_id,name,place_at,place_id)
    VALUES (now(),'example',pg_temp.sample(1,1),'Example',now(),gen_random_uuid());
COMMIT;
