use super::*;
use zack_core::old_files;
use zack_proto::ErrorCode;

#[tokio::test]
async fn removing_the_private_link_cannot_activate_a_public_copy_already_in_v1() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        let file: Id = sqlx::query_scalar("SELECT id FROM file")
            .fetch_one(&v1)
            .await
            .unwrap();
        sqlx::query("UPDATE doc SET body_md=$1")
            .bind(zack_proto::original::old_path(file))
            .execute(&v1)
            .await
            .unwrap();
        let report = migrate_v1(&source, Some(&v2), false, Some(KEK), None)
            .await
            .unwrap();
        assert!(report.applied, "{:?}", report.blockers);
        let ada = connect(&v2, "ada", true).await;
        let bob = connect(&v2, "bob", true).await;
        let core = Core::new(v2.clone(), None);
        let check = async || {
            assert_eq!(
                old_files::read(&core, ada, file).await,
                Err(ErrorCode::NotFound)
            );
            assert!(old_files::read(&core, bob, file).await.is_ok());
        };
        check().await;
        sqlx::query("UPDATE pages SET markdown='' WHERE slug='geheim'")
            .execute(&v2)
            .await
            .unwrap();
        check().await;
    })
    .await;
}

pub(super) async fn connect(v2: &PgPool, handle: &str, private: bool) -> Principal {
    let (workspace, actor, connection) = sqlx::query_as(
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key,scopes)
         SELECT workspace_id,id,'test','test','',CASE WHEN $2 THEN '{private}' ELSE '{}' END::text[]
         FROM actors WHERE handle=$1 RETURNING workspace_id,actor_id,id")
        .bind(handle).bind(private).fetch_one(v2).await.unwrap();
    Principal {
        workspace,
        actor,
        connection,
        private,
    }
}

#[tokio::test]
async fn copying_a_private_file_address_never_grants_access() {
    between_databases(|source, target| async move {
        let (v1, v2) = seeded(&source, &target).await;
        let file: Id = sqlx::query_scalar("SELECT id FROM file")
            .fetch_one(&v1)
            .await
            .unwrap();
        let path = zack_proto::original::old_path(file);
        sqlx::query("UPDATE doc SET body_md=$1 WHERE slug='geheim'")
            .bind(&path)
            .execute(&v1)
            .await
            .unwrap();
        let run = async || {
            migrate_v1(&source, Some(&v2), false, Some(KEK), None)
                .await
                .unwrap()
        };
        let report = run().await;
        assert!(report.applied, "{:?}", report.blockers);
        let bob = connect(&v2, "bob", true).await;
        let ada = connect(&v2, "ada", true).await;
        let agent = connect(&v2, "ada-agent", true).await;
        let core = Core::new(v2.clone(), None);
        let check = async || {
            let (name, mime, data) = old_files::read(&core, bob, file).await.unwrap();
            assert_eq!(
                (name.as_str(), mime.as_str(), data.as_slice()),
                ("a.txt", "text/plain", &b"hello"[..])
            );
            for who in [ada, agent] {
                assert_eq!(
                    old_files::read(&core, who, file).await,
                    Err(ErrorCode::NotFound)
                );
            }
        };
        check().await;
        sqlx::query("UPDATE pages SET markdown=$1 WHERE slug='handbuch'")
            .bind(&path)
            .execute(&v2)
            .await
            .unwrap();
        check().await;
        assert!(run().await.tables.values().all(|r| r.imported == 0));
        check().await;
        sqlx::query("UPDATE pages SET markdown='' WHERE slug='geheim'")
            .execute(&v2)
            .await
            .unwrap();
        for who in [bob, ada, agent] {
            assert_eq!(
                old_files::read(&core, who, file).await,
                Err(ErrorCode::NotFound)
            );
        }
    })
    .await;
}
