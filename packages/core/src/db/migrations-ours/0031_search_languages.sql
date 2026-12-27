-- A text as search reads it: ё as е, and every sign as a space. Postgres would keep a file
-- name, a link or a mail address as one word, but people search for a part of it.
CREATE FUNCTION ours_plain(body text) RETURNS text
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
  SELECT translate(body, 'ёЁ!"#$%&()*+,-./:;<=>?@[\]^_`{|}~', 'еЕ                               ') $$;
--> statement-breakpoint
-- Raised and lowered digits as plain ones: H₂O is H2O, 25m² is 25m2. Looking for them
-- first is much faster than translating a text that has none.
CREATE FUNCTION ours_digits(body text) RETURNS text
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
  SELECT CASE WHEN body ~ '[⁰¹²³⁴⁵⁶⁷⁸⁹₀₁₂₃₄₅₆₇₈₉]'
    THEN translate(body, '⁰¹²³⁴⁵⁶⁷⁸⁹₀₁₂₃₄₅₆₇₈₉', '01234567890123456789') ELSE body END $$;
--> statement-breakpoint
-- The words of a text for search, in German, English and Russian at once: the stem of
-- each word in every language, and the word as written. ('russian' takes Latin letters
-- as English.) Postgres ends a word at a raised or lowered digit, so a text with those
-- gets its words with plain digits as well.
-- Without positions, and read in pieces, because one tsvector of a long text can pass its
-- 1 MB limit. The pieces overlap, so no word is cut. Where even the words alone are too
-- many, the result is only '!', and ours_hits reads a source like that itself.
-- "public" is named because Postgres runs it without a search path in ANALYZE and a restore.
-- The cost tells Postgres to use an index and never to work this out for each row.
CREATE FUNCTION ours_words(body text) RETURNS tsvector
LANGUAGE plpgsql IMMUTABLE STRICT PARALLEL SAFE COST 1000000 AS $$
DECLARE
  piece text;
  words tsvector := '';
BEGIN
  FOR n IN 0..length(body) / 100000 LOOP
    piece := public.ours_plain(substr(body, n * 100000 + 1, 102100));
    words := words || strip(to_tsvector('pg_catalog.german', piece))
      || strip(to_tsvector('pg_catalog.russian', piece))
      || strip(to_tsvector('pg_catalog.simple', piece));
    IF public.ours_digits(piece) <> piece THEN
      words := words || strip(to_tsvector('pg_catalog.simple', public.ours_digits(piece)));
    END IF;
  END LOOP;
  RETURN words;
EXCEPTION WHEN program_limit_exceeded THEN
  RETURN '''!''';
END $$;
--> statement-breakpoint
-- The names of a page: its title and what else it is called.
CREATE FUNCTION ours_page_names(title text, aliases text[]) RETURNS text
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$ SELECT title || ' ' || array_to_string(aliases, ' ') $$;
--> statement-breakpoint
-- The other form of a Russian stem that gains or loses a vowel: "кошк" (кошки) and
-- "кошек". Postgres keeps them apart, and "сколько", "для" and "нет" ask for the second.
CREATE FUNCTION ours_other_stems(stem text) RETURNS text[]
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
  SELECT CASE
    WHEN stem ~ '[бвгджзлмнпрстфхцчшщ]к$' THEN ARRAY[left(stem, -1) || 'ек', left(stem, -1) || 'ок']
    WHEN stem ~ '[бвгджзлмнпрстфхцчшщ][ео]к$' THEN ARRAY[left(stem, -2) || 'к']
    ELSE '{}' END $$;
--> statement-breakpoint
-- What finds one word of a query in ours_words: its stems, or a word that begins with it.
CREATE FUNCTION ours_word_query(word text) RETURNS tsquery
LANGUAGE plpgsql IMMUTABLE PARALLEL SAFE AS $$
DECLARE
  plain text := lower(public.ours_digits(public.ours_plain(word)));
  found tsquery;
  stems text[];
  parts text;
BEGIN
  -- One letter or digit stands for itself only.
  SELECT string_agg(part || CASE WHEN length(part) > 1 THEN ':*' ELSE '' END, ' & ')
    INTO parts FROM regexp_split_to_table(plain COLLATE pg_c_utf8, '[^[:alnum:]]+') part WHERE part <> '';
  IF parts IS NULL THEN RETURN NULL; END IF;
  found := to_tsquery('pg_catalog.simple', parts);
  IF to_tsvector('pg_catalog.german', plain) <> '' THEN
    found := found || plainto_tsquery('pg_catalog.german', plain);
  END IF;
  stems := tsvector_to_array(to_tsvector('pg_catalog.russian', plain));
  IF cardinality(stems) > 0 THEN
    found := found || plainto_tsquery('pg_catalog.russian', plain);
  END IF;
  IF cardinality(stems) = 1 THEN
    SELECT coalesce(found || string_agg(quote_literal(other), ' | ')::tsquery, found)
      INTO found FROM unnest(public.ours_other_stems(stems[1])) other;
  END IF;
  RETURN found;
END $$;
--> statement-breakpoint
-- Whether a text says exactly this, word for word or in other forms of the words. A
-- language takes part only when none of the words is small in it: German would read
-- "red hat" as "red". It reads the text, so the cost makes Postgres ask it last, only
-- about records that have the words. The words as written come first, because looking
-- for them is many times faster than taking a text apart.
CREATE FUNCTION ours_says(body text, phrase text) RETURNS boolean
LANGUAGE plpgsql IMMUTABLE STRICT PARALLEL SAFE COST 1000000 AS $$
DECLARE
  said text := lower(public.ours_digits(phrase));
  words text[] := array_remove(regexp_split_to_array(said COLLATE pg_c_utf8, '[^[:alnum:]]+'), '');
  every int;
  german tsquery;
  russian tsquery;
BEGIN
  IF lower(public.ours_digits(body)) COLLATE pg_c_utf8
    ~ ('(^|[^[:alnum:]])' || array_to_string(words, '[^[:alnum:]]+') || '($|[^[:alnum:]])')
    THEN RETURN true; END IF;
  every := numnode(phraseto_tsquery('pg_catalog.simple', said));
  german := phraseto_tsquery('pg_catalog.german', said);
  russian := phraseto_tsquery('pg_catalog.russian', said);
  RETURN (numnode(german) = every AND to_tsvector('pg_catalog.german', body) @@ german)
    OR (numnode(russian) = every AND to_tsvector('pg_catalog.russian', body) @@ russian);
EXCEPTION WHEN program_limit_exceeded THEN
  RETURN false;
END $$;
--> statement-breakpoint
CREATE INDEX "ours_doc_names" ON "doc" USING gin (ours_words(ours_page_names("title", "aliases")));--> statement-breakpoint
CREATE INDEX "ours_doc_summary" ON "doc" USING gin (ours_words("stand_md"));--> statement-breakpoint
CREATE INDEX "ours_doc_text" ON "doc" USING gin (ours_words(coalesce("agent_notes", '') || ' ' || left("body_md", 20000)));--> statement-breakpoint
CREATE INDEX "ours_doc_entry_text" ON "doc_entry" USING gin (ours_words("text")) WHERE "review_state" = 'accepted';--> statement-breakpoint
CREATE INDEX "ours_task_title" ON "task" USING gin (ours_words("title"));--> statement-breakpoint
CREATE INDEX "ours_task_text" ON "task" USING gin (ours_words("body"));--> statement-breakpoint
CREATE INDEX "ours_timeline_title" ON "timeline_entry" USING gin (ours_words("title"));--> statement-breakpoint
CREATE INDEX "ours_timeline_text" ON "timeline_entry" USING gin (ours_words("body"));--> statement-breakpoint
CREATE INDEX "ours_source_title" ON "source" USING gin (ours_words("title"));--> statement-breakpoint
CREATE INDEX "ours_source_text" ON "source" USING gin (ours_words("text"));--> statement-breakpoint
-- The records of one kind with any of these words, by the indexes alone: no text is read.
-- hits: how many of the words a record has. share: the same from 0 to 1, where a rare
-- word counts for more than one that many records have. score: the share again, where a
-- word in the title counts three times and one in the summary twice. rarity: what each
-- word counts for, the same in every row. A word that no record has is as rare as one
-- that a single record has.
-- It reads the tables as its caller sees them. Only the meetings that others keep to
-- themselves are hidden by the app, not by a policy, so those need the reader: neither
-- they nor their timeline entries count or come back. Without a reader nothing is left out,
-- and the caller has to hide them. Next to a word that most records have,
-- Postgres would rather read every row than the index, so that is switched off here.
CREATE FUNCTION ours_hits(what text, words text[], reader uuid)
RETURNS TABLE (id uuid, hits int, share real, score real, rarity real[])
LANGUAGE plpgsql STABLE ROWS 100 SET enable_seqscan = off SET jit = off AS $$
DECLARE
  finds tsquery[] := ARRAY(SELECT ours_word_query(w) FROM unnest(words) WITH ORDINALITY u(w, n) ORDER BY n);
  hit_ids uuid[] := '{}';
  hit_words int[] := '{}';
  hit_parts real[] := '{}';
  total bigint;
  hidden uuid[] := '{}';
  path text := current_setting('search_path');
BEGIN
  -- Under a policy Postgres would leave these indexes aside: see acl_read in install.ts.
  -- "search" looks there already, "prime" does not.
  IF row_security_active('public.doc') THEN
    PERFORM set_config('search_path', 'acl_read, public', true);
  END IF;
  IF what = 'page' THEN
    SELECT count(*) INTO total FROM doc;
    SELECT array_agg(f.a), array_agg(f.b), array_agg(f.c) INTO hit_ids, hit_words, hit_parts FROM (
      SELECT d.id a, n::int b, 3::real c FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN doc d ON ours_words(ours_page_names(d.title, d.aliases)) @@ q
      UNION ALL SELECT d.id, n::int, 2 FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN doc d ON ours_words(d.stand_md) @@ q
      UNION ALL SELECT d.id, n::int, 1 FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN doc d ON ours_words(coalesce(d.agent_notes, '') || ' ' || left(d.body_md, 20000)) @@ q
      UNION ALL SELECT e.doc_id, n::int, 1 FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN doc_entry e ON e.review_state = 'accepted' AND ours_words(e.text) @@ q) f;
  ELSIF what = 'entry' THEN
    SELECT count(*) INTO total FROM doc_entry WHERE review_state = 'accepted';
    SELECT array_agg(f.a), array_agg(f.b), array_agg(f.c) INTO hit_ids, hit_words, hit_parts FROM (
      SELECT e.id a, n::int b, 1::real c FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN doc_entry e ON e.review_state = 'accepted' AND ours_words(e.text) @@ q) f;
  ELSIF what = 'task' THEN
    SELECT count(*) INTO total FROM task;
    SELECT array_agg(f.a), array_agg(f.b), array_agg(f.c) INTO hit_ids, hit_words, hit_parts FROM (
      SELECT t.id a, n::int b, 3::real c FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN task t ON ours_words(t.title) @@ q
      UNION ALL SELECT t.id, n::int, 1 FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN task t ON ours_words(t.body) @@ q) f;
  ELSIF what = 'timeline' THEN
    SELECT count(*) INTO total FROM timeline_entry;
    hidden := ARRAY(SELECT t.id FROM timeline_entry t WHERE t.source_id IN (
      SELECT m.source_id FROM meeting m WHERE m.owner_id <> reader AND m.shared_at IS NULL));
    SELECT array_agg(f.a), array_agg(f.b), array_agg(f.c) INTO hit_ids, hit_words, hit_parts FROM (
      SELECT t.id a, n::int b, 3::real c FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN timeline_entry t ON ours_words(t.title) @@ q
      UNION ALL SELECT t.id, n::int, 1 FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN timeline_entry t ON ours_words(t.body) @@ q) f;
  ELSIF what = 'source' THEN
    SELECT count(*) INTO total FROM source;
    hidden := ARRAY(SELECT s.id FROM source s WHERE s.id IN (
      SELECT m.source_id FROM meeting m WHERE m.owner_id <> reader AND m.shared_at IS NULL));
    SELECT array_agg(f.a), array_agg(f.b), array_agg(f.c) INTO hit_ids, hit_words, hit_parts FROM (
      SELECT s.id a, n::int b, 3::real c FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN source s ON ours_words(s.title) @@ q
      UNION ALL SELECT s.id, n::int, 1 FROM unnest(finds) WITH ORDINALITY u(q, n)
        JOIN source s ON ours_words(s.text) @@ q
      UNION ALL SELECT s.id, n::int, 1 FROM source s CROSS JOIN unnest(words) WITH ORDINALITY u(w, n)
        WHERE ours_words(s.text) @@ '''!'''::tsquery
          AND lower(ours_digits(s.text)) COLLATE pg_c_utf8 ~ ('(^|[^[:alnum:]])' || regexp_replace(lower(ours_digits(w)), '([^[:alnum:]])', '\\\1', 'g'))) f;
  ELSE
    RAISE EXCEPTION 'ours_hits: no such kind: %', what;
  END IF;
  total := total - cardinality(hidden);
  PERFORM set_config('search_path', path, true);
  RETURN QUERY
  WITH found AS (
    SELECT f.i, f.w, max(f.p) p FROM unnest(hit_ids, hit_words, hit_parts) f(i, w, p)
    WHERE NOT EXISTS (SELECT FROM unnest(hidden) h WHERE h = f.i) GROUP BY f.i, f.w
  ), rare AS (
    SELECT n::int w, ln(1 + (total + 0.5) / (greatest(count(f.i), 1) + 0.5))::real r
    FROM generate_subscripts(words, 1) n LEFT JOIN found f ON f.w = n GROUP BY n
  ), whole AS (SELECT sum(r) r, array_agg(r ORDER BY w) each FROM rare)
  SELECT f.i, count(*)::int, (sum(rare.r) / whole.r)::real, (sum(rare.r * f.p) / whole.r)::real, whole.each
  FROM found f JOIN rare USING (w) CROSS JOIN whole GROUP BY f.i, whole.r, whole.each;
END $$;
--> statement-breakpoint
-- For the image before this migration, which asks for sources this way and hides the
-- meetings of others itself.
CREATE OR REPLACE FUNCTION ours_source_hits(words text[]) RETURNS TABLE (source_id uuid, hits bigint)
LANGUAGE sql STABLE AS $$ SELECT id, hits::bigint FROM ours_hits('source', words, NULL) $$;
--> statement-breakpoint
DROP INDEX IF EXISTS "ours_source_words", "source_search_de", "source_search_simple", "doc_search_de", "doc_search_simple",
  "doc_entry_search_de", "doc_entry_search_simple", "task_search_de", "task_search_simple",
  "timeline_entry_search_de", "timeline_entry_search_simple";
--> statement-breakpoint
DROP FUNCTION ours_source_words(text, text);
