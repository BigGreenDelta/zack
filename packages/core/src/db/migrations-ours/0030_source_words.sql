-- The words of a source, for search: German stems and the words as written, without
-- positions. Every sign becomes a space first, as in what is typed: Postgres would keep a
-- file name, a link or a mail address as one word. The collation knows the letters of all
-- languages, whatever the database is set to.
-- Read in pieces, because one tsvector of a long text can pass its 1 MB limit. The pieces
-- overlap, so no word is cut. Where even the words alone are too many, the result is only
-- '!', and ours_source_hits reads that text itself.
-- The cost tells Postgres to use the index and never to work this out for each row.
CREATE FUNCTION ours_source_words(title text, body text) RETURNS tsvector
LANGUAGE plpgsql IMMUTABLE STRICT COST 1000000 AS $$
DECLARE
  whole text := title || ' ' || body;
  piece text;
  words tsvector := '';
BEGIN
  FOR n IN 0..length(whole) / 100000 LOOP
    piece := regexp_replace(substr(whole, n * 100000 + 1, 102100) COLLATE pg_c_utf8,
      '[^[:alnum:]]+', ' ', 'g');
    words := words || strip(to_tsvector('pg_catalog.german', piece))
      || strip(to_tsvector('pg_catalog.simple', piece));
  END LOOP;
  RETURN words;
EXCEPTION WHEN program_limit_exceeded THEN
  RETURN '''!''';
END $$;
--> statement-breakpoint
CREATE INDEX "ours_source_words" ON "source" USING gin (ours_source_words("title", "text"));
--> statement-breakpoint
-- The sources with any of these words, and how many of them each has. It reads "source"
-- as its caller sees it. Next to a word that most sources have, Postgres would rather
-- read every row than the index, so that is switched off here.
CREATE FUNCTION ours_source_hits(words text[]) RETURNS TABLE (source_id uuid, hits bigint)
LANGUAGE plpgsql STABLE SET enable_seqscan = off AS $$
BEGIN
  RETURN QUERY
  SELECT found.id, count(DISTINCT found.word) FROM (
    SELECT s.id, w.word FROM unnest(words) w(word) JOIN source s
      ON ours_source_words(s.title, s.text) @@ (to_tsquery('german', w.word) || to_tsquery('simple', w.word || ':*'))
    UNION ALL
    SELECT s.id, w.word FROM source s CROSS JOIN unnest(words) w(word)
      WHERE ours_source_words(s.title, s.text) @@ '''!'''::tsquery
        AND lower(s.title || ' ' || s.text) ~ ('(^|[^[:alnum:]])' || w.word)
  ) found GROUP BY found.id;
END $$;
