SET LOCAL lock_timeout = '2s';
SET LOCAL statement_timeout = '1min';

-- Row access still requires the live connection. Never update the original digest.
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname='zack_runtime') THEN
        GRANT UPDATE (transcript,note,title) ON saved_chats TO zack_runtime;
    END IF;
END $$;
