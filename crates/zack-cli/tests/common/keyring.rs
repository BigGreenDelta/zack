//! Run only inside the disposable Secret Service created by scripts/test-keyring.sh.
use super::*;

fn isolated() {
    assert_eq!(
        std::env::var("ZACK_TEST_PRIVATE_KEYRING").as_deref(),
        Ok("1")
    );
    assert!(!zack_credentials::file_requested());
}

fn metadata(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(v["credential_store"]["keyring"].is_string());
    for k in ["access_token", "refresh_token", "proof_private_key_b64"] {
        assert!(v.get(k).is_none(), "{k} on disk");
    }
    v
}

fn legacy(bench: &Bench, origin: &str) -> PathBuf {
    // Explicit file fixture, as written before the store field existed.
    bench.sign_in(origin, 0);
    let path = bench.store.dir(PROFILE).unwrap().join("profile.json");
    let mut v: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("credential_store");
    fs::write(&path, v.to_string()).unwrap();
    path
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "scripts/test-keyring.sh"]
async fn migrate_once_across_processes() {
    isolated();
    let bench = Bench::new();
    let mock = bench.mock(rotating()).await;
    let path = legacy(&bench, &mock.origin);
    check_rotation(&bench, &mock).await;
    let mut altered = metadata(&path);
    altered["origin"] = "https://other.example".into();
    fs::write(&path, altered.to_string()).unwrap();
    assert!(bench.store.load(PROFILE).is_err());
}

#[tokio::test]
#[ignore = "scripts/test-keyring.sh"]
async fn interrupted_file_replace_preserves_the_successor() {
    isolated();
    let bench = Bench::new();
    let dir = bench.store.dir(PROFILE).unwrap();
    let path = dir.join("profile.json");
    let freeze = dir.clone();
    let rotate = rotating();
    let mock = bench
        .mock(move |call| {
            if call.target == "/oauth/token" {
                // Migration is complete before the request. Deny the subsequent atomic rename.
                metadata(&freeze.join("profile.json"));
                chmod(&freeze, 0o500);
            }
            rotate(call)
        })
        .await;
    legacy(&bench, &mock.origin);
    let result = bench.client().call_op("prime", &json!({}), None).await;
    chmod(&dir, 0o700);
    assert!(result.is_err());
    let old = metadata(&path);
    let recovered = bench.store.load(PROFILE).unwrap();
    assert_ne!(old["token_expires_at"], json!(recovered.token_expires_at));
    assert_eq!(recovered.refresh_token, "rt-1");
    assert!(recovered.refresh_unknown_since.is_none());
    bench
        .client()
        .call_op("prime", &json!({}), None)
        .await
        .unwrap();
    assert_eq!(mock.to("/oauth/token").len(), 1);
}
