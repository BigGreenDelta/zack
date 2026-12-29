use super::*;

/// No intervening server startup, background worker or manual ANALYZE.
#[tokio::test]
async fn imported_words_and_planner_statistics_are_available_on_commit() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        sqlx::query("UPDATE doc SET body_md='Flying telescopes. Библиотеки открываются вечером.' WHERE slug='handbuch'")
            .execute(&v1).await.unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None).await.unwrap();
        assert!(report.applied, "{:?}", report.blockers);
        assert_eq!(count(&v2, "SELECT count(*) FROM pg_class WHERE oid IN
            ('search_documents'::regclass,'search_postings'::regclass) AND reltuples>0").await, 2);
        let ada = files::connect(&v2, "ada", true).await;
        let core = Core::new(v2, None);
        for query in ["telescopes", "библиотека"] {
            let hits = archives::call(&core, ada, "search", json!({"query":query})).await.unwrap();
            assert!(hits.to_string().contains("40000000-0000-4000-8000-000000000001"), "{query}: {hits}");
        }
    }).await;
}
