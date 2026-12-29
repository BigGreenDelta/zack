use base64::{Engine, engine::general_purpose::STANDARD};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::sync::Arc;
use tear_pbt::prelude::*;
use tokio::{sync::Barrier, task::JoinSet};
use uuid::Uuid;
use zack_proto::{ErrorCode::*, *};
use zack_vault::{
    Tx, VaultRoot,
    crypto::{self, Binding},
    leases, one_use, store,
    v1_compat::unseal_v1,
};

fn flip(bytes: &mut [u8], bit: usize) {
    bytes[(bit / 8) % bytes.len()] ^= 1 << (bit % 8);
}

fn changed(id: Id, bit: usize) -> Id {
    Id::from_u128(id.as_u128() ^ (1 << (bit % 128)))
}

fn random_bytes() -> Gen<Vec<u8>> {
    gens::u32_range(0..=8192).flat_map(|len| gens::bytes_len(len as usize..=len as usize))
}

fn binding_ids() -> Gen<(Id, Id, Id)> {
    gens::bytes_len(48..=48).map(|bytes| {
        let id = |i| Id::from_slice(&bytes[i..i + 16]).unwrap();
        (id(0), id(16), id(32))
    })
}

#[tear_pbt::test]
fn envelope_roundtrip_and_authentication() {
    property(
        (
            random_bytes(),
            binding_ids(),
            gens::i64_range(1..=i64::MAX),
            gens::u64_range(1..=i64::MAX as u64),
            gens::u32_range(0..=u32::MAX),
        ),
        |_, (bytes, (workspace, collection, object), version, epoch, bit)| {
            let bit = bit as usize;
            let root = VaultRoot::new(epoch, [42; 32]);
            let name = format!("TOKEN_{bit}");
            let b = Binding {
                workspace,
                collection,
                object,
                name: &name,
                version,
                r#use: None,
            };
            // Secret is UTF-8 without NUL. Exercise exact byte lengths including both endpoints.
            let text: String = bytes
                .iter()
                .map(|byte| char::from(1 + byte % 127))
                .collect();
            for plain in [text, String::new(), "🗝".repeat(2048)] {
                let secret = Secret::new(plain).unwrap();
                let mut env = crypto::seal(&root, &b, &secret).unwrap();
                assert_eq!(env.epoch, epoch as i64);
                assert!(
                    crypto::unseal(&root, &b, &env).unwrap().expose().as_bytes()
                        == secret.expose().as_bytes()
                );
                for field in 0..5 {
                    let mutate = |e: &mut crypto::Envelope| {
                        flip(
                            match field {
                                0 => &mut e.ciphertext,
                                1 => &mut e.wrapped_dek,
                                2 => &mut e.wrapping_nonce,
                                3 => &mut e.data_nonce,
                                _ => &mut e.salt,
                            },
                            bit,
                        )
                    };
                    mutate(&mut env);
                    assert_eq!(crypto::unseal(&root, &b, &env).unwrap_err(), Forbidden);
                    mutate(&mut env);
                }
                let mut other = name.as_bytes().to_vec();
                flip(&mut other, (bit / 7 % name.len()) * 8 + bit % 7);
                for wrong in [
                    Binding {
                        workspace: changed(workspace, bit),
                        ..b
                    },
                    Binding {
                        collection: changed(collection, bit),
                        ..b
                    },
                    Binding {
                        object: changed(object, bit),
                        ..b
                    },
                    Binding {
                        name: std::str::from_utf8(&other).unwrap(),
                        ..b
                    },
                    Binding {
                        version: version ^ (1 << (bit % 63)),
                        ..b
                    },
                ] {
                    assert_eq!(crypto::unseal(&root, &wrong, &env).unwrap_err(), Forbidden)
                }
                env.epoch ^= 1 << (bit % 63);
                assert_eq!(crypto::unseal(&root, &b, &env).unwrap_err(), Unavailable);
            }
        },
    )
    .runs(100)
    .check();
}

#[tear_pbt::test]
fn arbitrary_binary_payloads() {
    property(
        (random_bytes(), binding_ids()),
        |_, (bytes, (workspace, collection, object))| {
            let root = VaultRoot::new(1, [42; 32]);
            let mut recovered = Vec::new();
            // 6144 raw bytes occupy the full 8192-byte Secret after base64 encoding.
            for (i, chunk) in bytes.chunks(6144).enumerate() {
                let b = Binding {
                    workspace,
                    collection,
                    object,
                    name: "BINARY",
                    version: i as i64 + 1,
                    r#use: None,
                };
                let secret = Secret::new(STANDARD.encode(chunk)).unwrap();
                let env = crypto::seal(&root, &b, &secret).unwrap();
                let value = crypto::unseal(&root, &b, &env).unwrap();
                recovered.extend(STANDARD.decode(value.expose()).unwrap());
            }
            assert!(bytes == recovered);
        },
    )
    .runs(100)
    .check();
}

#[tear_pbt::test]
fn node_v1_rejects_tampering() {
    // Independent Node fixture. v1 puts its 16-byte tag immediately after the nonce.
    const WRAPPED: &str =
        "AwMDAwMDAwMDAwMDgolTpMjnGXOcVY+iuOxuRvpjFpj9hjVrr/7kZc4bJqq6MaNPhc3AsK4Sv0SoSIRx";
    const VALUE: &str = "BAQEBAQEBAQEBAQELda4AhYYjahHxD6uCGEjyGwpvWKRZuo7/jU=";
    property(
        (
            gens::u32_range(0..=u32::MAX),
            gens::u8_range(0..=27),
            gens::alphanumeric(),
        ),
        |_, (bit, len, suffix)| {
            let workspace = "00000000-0000-4000-8000-00000000000a".parse().unwrap();
            let bundle = "00000000-0000-4000-8000-00000000000b".parse().unwrap();
            let bit = bit as usize;
            let name = "DATABASE_URL";
            let open = |w, b, n: &str, v, key: &str, value: &str| {
                unseal_v1(&[9; 32], Some(&[1; 32]), w, b, n, v, key, value)
            };
            assert!(
                open(workspace, bundle, name, 1, WRAPPED, VALUE)
                    .unwrap()
                    .expose()
                    == "hello-zack"
            );
            let bad_name = format!("{name}_{suffix}");
            for (w, b, n, v) in [
                (changed(workspace, bit), bundle, name, 1),
                (workspace, changed(bundle, bit), name, 1),
                (workspace, bundle, bad_name.as_str(), 1),
                (workspace, bundle, name, 1 ^ (1 << (bit % 31))),
            ] {
                assert_eq!(open(w, b, n, v, WRAPPED, VALUE).unwrap_err(), Forbidden);
            }
            for wrapped in [true, false] {
                let text = if wrapped { WRAPPED } else { VALUE };
                let mut bytes = STANDARD.decode(text).unwrap();
                flip(&mut bytes[12..28], bit);
                let mut invalid = text.as_bytes().to_vec();
                invalid[bit % text.len()] = b'!';
                for bad in [
                    String::from_utf8(invalid).unwrap(),
                    STANDARD.encode(&bytes[..len as usize]),
                    STANDARD.encode(&bytes),
                ] {
                    let (key, value) = if wrapped {
                        (bad.as_str(), VALUE)
                    } else {
                        (WRAPPED, bad.as_str())
                    };
                    assert_eq!(
                        open(workspace, bundle, name, 1, key, value).unwrap_err(),
                        Forbidden
                    );
                }
            }
        },
    )
    .runs(100)
    .check();
}

const CANARY: &str = "ZACK_PRIVATE_CANARY_TEAR_7da2f2";
const IDEM: &str = "tear-key-request-0001";
fn root() -> VaultRoot {
    VaultRoot::new(1, [42; 32])
}
fn clean(text: &str) {
    assert!(!text.contains(CANARY), "private canary in public output")
}

async fn begin(pool: &PgPool, a: AuthContext) -> Tx<'static> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "SELECT set_config('zack.workspace_id',$1,true),set_config('zack.actor_id',$2,true)",
    )
    .bind(a.workspace.to_string())
    .bind(a.actor.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx
}

struct Fixture {
    owner: AuthContext,
    agent: AuthContext,
    request: KeyRequestInput,
    batch: Batch,
    receipt: KeyReceiveInput,
}
async fn fixture(pool: &PgPool) -> Fixture {
    let workspace = Uuid::new_v4();
    let principal = || AuthContext {
        workspace,
        actor: Uuid::new_v4(),
        connection: Uuid::new_v4(),
        private: true,
    };
    let owner = principal();
    let agent = principal();
    let mut tx = begin(pool, owner).await;
    sqlx::query("INSERT INTO workspaces(id,slug) VALUES($1,$2)")
        .bind(workspace)
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    for (a, kind, role, parent) in [
        (owner, "human", "owner", None),
        (agent, "agent", "member", Some(owner.actor)),
    ] {
        sqlx::query(
            "INSERT INTO actors(workspace_id,id,name,handle,kind,role,owner_id)
                     VALUES($1,$2,$3,$3,$4,$5,$6)",
        )
        .bind(workspace)
        .bind(a.actor)
        .bind(role)
        .bind(kind)
        .bind(role)
        .bind(parent)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query("INSERT INTO connections(workspace_id,id,actor_id,device_label,client_id,proof_public_key)
                     VALUES($1,$2,$3,'test','cli',$4)")
            .bind(workspace).bind(a.connection).bind(a.actor).bind(&[1u8;32][..]).execute(&mut *tx).await.unwrap();
    }
    let collection = store::collection(
        &mut tx,
        &root(),
        owner,
        KeyCollectionInput {
            id: Uuid::new_v4(),
            slug: "service".into(),
            expected: Rev::ZERO,
            purpose: "Race fixture".into(),
            visible_to: vec![agent.actor],
            writers: vec![],
            approvers: vec![owner.actor],
            two_yeses: None,
        },
    )
    .await
    .unwrap();
    clean(&serde_json::to_string(&collection).unwrap());
    let key = store::set(
        &mut tx,
        &root(),
        owner,
        KeySetInput {
            r#ref: "service/TOKEN".parse().unwrap(),
            expected: Rev::ZERO,
            value: Secret::new(CANARY.into()).unwrap(),
            r#use: None,
        },
    )
    .await
    .unwrap();
    clean(&serde_json::to_string(&key).unwrap());
    let request = KeyRequestInput {
        refs: vec![key],
        target: Target {
            actor: agent.actor,
            connection: agent.connection,
        },
        minutes: Minutes::Fifteen,
        reason: "test".into(),
        issue: None,
        show: false,
    };
    let batch = leases::request(&mut tx, &root(), agent, IDEM, request.clone())
        .await
        .unwrap();
    clean(&serde_json::to_string(&batch).unwrap());
    assert_eq!(batch.state, BatchState::Pending);
    let handoff = Uuid::new_v4();
    let deadline:Time=sqlx::query_scalar("INSERT INTO requests(workspace_id,id,kind,requester_id,requester_connection_id,
        claimed_by,claimant_connection_id,state,body,deadline)
        VALUES($1,$2,'handoff',$3,$4,$5,$6,'released','{}',clock_timestamp()+interval '1 hour') RETURNING deadline")
        .bind(workspace).bind(handoff).bind(agent.actor).bind(agent.connection).bind(owner.actor).bind(owner.connection)
        .fetch_one(&mut *tx).await.unwrap();
    let saved = one_use::store_one_use(
        &mut tx,
        &root(),
        owner,
        handoff,
        agent.connection,
        Secret::new(CANARY.into()).unwrap(),
        deadline,
    )
    .await
    .unwrap();
    clean(&serde_json::to_string(&saved).unwrap());
    let Ref::Object { id, .. } = saved.r#ref else {
        panic!()
    };
    let receipt = KeyReceiveInput {
        id,
        expected: saved.rev,
    };
    tx.commit().await.unwrap();
    Fixture {
        owner,
        agent,
        request,
        batch,
        receipt,
    }
}

// The vault exposes expiry on read, with no public sweep operation. Advance only
// the two pending fixture deadlines under the same row locks as grant, then
// observe expiry through the real idempotent request path.
async fn expire(tx: &mut Tx<'_>, e: &Fixture) -> Option<BatchState> {
    let lock: Option<Id> = sqlx::query_scalar(
        "SELECT b.id FROM key_batches b JOIN requests r
        ON r.workspace_id=b.workspace_id AND r.id=b.id
        WHERE b.workspace_id=$1 AND b.id=$2 AND b.state='pending' AND r.state='pending'
        FOR UPDATE OF r,b",
    )
    .bind(e.agent.workspace)
    .bind(e.batch.id)
    .fetch_optional(&mut **tx)
    .await
    .unwrap();
    lock?;
    let deadline: Time = sqlx::query_scalar(
        "UPDATE key_batches SET deadline=clock_timestamp()
        WHERE workspace_id=$1 AND id=$2 RETURNING deadline",
    )
    .bind(e.agent.workspace)
    .bind(e.batch.id)
    .fetch_one(&mut **tx)
    .await
    .unwrap();
    sqlx::query("UPDATE requests SET deadline=$3 WHERE workspace_id=$1 AND id=$2")
        .bind(e.agent.workspace)
        .bind(e.batch.id)
        .bind(deadline)
        .execute(&mut **tx)
        .await
        .unwrap();
    let replay = leases::request(tx, &root(), e.agent, IDEM, e.request.clone())
        .await
        .unwrap();
    clean(&serde_json::to_string(&replay).unwrap());
    assert_eq!(replay.state, BatchState::Expired);
    Some(replay.state)
}

async fn race(pool: &PgPool, receivers: usize, order: u8) {
    let e = Arc::new(fixture(pool).await);
    let mut reviews = JoinSet::new();
    let mut reads = JoinSet::new();
    let ready = Arc::new(Barrier::new(receivers + 3));
    for i in 0..3 {
        let op = (i + order) % 3;
        let mut tx = begin(pool, if op == 2 { e.agent } else { e.owner }).await;
        let e = e.clone();
        let ready = ready.clone();
        reviews.spawn(async move {
            ready.wait().await;
            let winner = if op == 2 {
                expire(&mut tx, &e).await
            } else {
                let input = KeyGrantInput {
                    id: e.batch.id,
                    expected: e.batch.rev,
                    decision: if op == 0 {
                        Review::Approve
                    } else {
                        Review::Reject
                    },
                    target: e.batch.target,
                    minutes: e.batch.minutes,
                };
                let result = leases::grant(&mut tx, &root(), e.owner, input).await;
                clean(&serde_json::to_string(&result).unwrap());
                match result {
                    Ok(batch) => {
                        assert_eq!(
                            batch.state,
                            if op == 0 {
                                BatchState::Approved
                            } else {
                                BatchState::Rejected
                            }
                        );
                        Some(batch.state)
                    }
                    Err(StaleRevision | Expired | InvalidTransition) => None,
                    Err(error) => panic!("review failed: {error:?}"),
                }
            };
            tx.commit().await.unwrap();
            winner
        });
    }
    for _ in 0..receivers {
        let mut tx = begin(pool, e.agent).await;
        let e = e.clone();
        let ready = ready.clone();
        reads.spawn(async move {
            ready.wait().await;
            let result = one_use::receive(&mut tx, &root(), e.agent, e.receipt.clone()).await;
            clean(&format!("{result:?}"));
            let won = match result {
                Ok(value) => {
                    assert!(value.expose() == CANARY);
                    true
                }
                Err(Consumed) => false,
                Err(error) => panic!("receive failed: {error:?}"),
            };
            tx.commit().await.unwrap();
            won
        });
    }
    let mut winner = None;
    while let Some(task) = reviews.join_next().await {
        if let Some(state) = task.unwrap() {
            assert!(winner.replace(state).is_none(), "two decisions committed")
        }
    }
    let mut received = 0;
    while let Some(task) = reads.join_next().await {
        received += usize::from(task.unwrap())
    }
    assert_eq!(received, 1);
    let mut tx = begin(pool, e.agent).await;
    let replay = leases::request(&mut tx, &root(), e.agent, IDEM, e.request.clone())
        .await
        .unwrap();
    clean(&serde_json::to_string(&replay).unwrap());
    assert_eq!(replay.id, e.batch.id);
    assert_eq!(Some(replay.state), winner);
    assert!(replay.card.is_none());
    assert_eq!(
        replay.leases.len(),
        usize::from(replay.state == BatchState::Approved)
    );
    let erased: bool = sqlx::query_scalar(
        "SELECT consumed_at IS NOT NULL AND wrapped_dek IS NULL AND ciphertext IS NULL
        FROM one_use_secrets WHERE workspace_id=$1 AND id=$2",
    )
    .bind(e.agent.workspace)
    .bind(e.receipt.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert!(erased);
    assert_eq!(
        one_use::receive(&mut tx, &root(), e.agent, e.receipt.clone())
            .await
            .unwrap_err(),
        Consumed
    );
    let public_rows: Vec<String> = sqlx::query_scalar(
        "SELECT to_jsonb(r)::text FROM requests r WHERE workspace_id=$1
        UNION ALL SELECT to_jsonb(b)::text FROM key_batches b WHERE workspace_id=$1
        UNION ALL SELECT to_jsonb(l)::text FROM key_leases l WHERE workspace_id=$1",
    )
    .bind(e.agent.workspace)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(public_rows.len(), 3 + replay.leases.len());
    for row in public_rows {
        clean(&row)
    }
    tx.commit().await.unwrap();
}

#[tear_pbt::test]
fn postgres_review_and_receive_races() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let pool = rt
        .block_on(
            PgPoolOptions::new()
                .max_connections(16)
                .connect(&std::env::var("DATABASE_URL").expect("live DATABASE_URL")),
        )
        .unwrap();
    property(
        (gens::u8_range(2..=10), gens::u8_range(0..=2)),
        |_, (n, order)| {
            rt.block_on(race(&pool, n.into(), order));
        },
    )
    .runs(20)
    .check();
    rt.block_on(pool.close());
}
