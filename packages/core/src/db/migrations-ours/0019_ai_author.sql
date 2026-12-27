-- The usual handle trigger keeps the old spelling attached to this same ID.
-- The author can already have a suffix if somebody else owned zack-ki.
UPDATE actor SET name = 'Zack AI', handle = CASE
  WHEN handle = 'zack-ai' THEN handle
  WHEN EXISTS (SELECT FROM actor WHERE handle = 'zack-ai')
    OR EXISTS (SELECT FROM ours_agent_alias WHERE handle = 'zack-ai')
    THEN 'zack-ai-' || gen_random_uuid()
  ELSE 'zack-ai' END
WHERE kind = 'agent' AND owner_id IS NULL AND name = 'Zack KI';
--> statement-breakpoint
-- Even an older writer looking up only the German name cannot add a second author.
CREATE UNIQUE INDEX ours_one_ai_author ON actor ((true))
WHERE kind = 'agent' AND owner_id IS NULL AND name IN ('Zack KI', 'Zack AI');
