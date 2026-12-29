//! The tools of a service, as it listed them last. What it says about them is the word of a stranger:
//! a tool that turns harmless overnight waits for a person.
use super::{Server, SignsIn};
use crate::{App, db, keys::sha256};
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use zack_core::services::words;
use zack_proto::{ErrorCode, Id};

/// More than this about one tool is not read by anybody.
const ABOUT: usize = 4_000;
const INPUT: usize = 64 * 1024;

/// A tool in a list that just arrived.
pub struct Found {
    name: String,
    about: String,
    input: Value,
    read_only: bool,
    destructive: bool,
    fingerprint: [u8; 32],
}
impl Found {
    /// From the JSON of the service. Nothing for a name that could be mistaken for something else.
    pub fn new(tool: &Value) -> Option<Self> {
        let name = tool["name"].as_str()?;
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
        let input = &tool["inputSchema"];
        if !(1..=128).contains(&name.len())
            || !name.bytes().all(plain)
            || !input.is_object()
            || input.to_string().len() > INPUT
        {
            tracing::warn!("a service listed a tool that Zack does not take");
            return None;
        }
        let hints = &tool["annotations"];
        let read_only = hints["readOnlyHint"] == true;
        // Without a word about it, it may destroy something.
        let destructive = !read_only && hints["destructiveHint"] != false;
        let about = tool["description"].as_str().unwrap_or_default();
        // Keys are sorted, so the same tool always has the same one.
        let whole = json!([name, about, input, tool["outputSchema"], hints]);
        Some(Self {
            name: name.into(),
            about: about.chars().take(ABOUT).collect(),
            input: input.clone(),
            read_only,
            destructive,
            fingerprint: sha256(whole.to_string().as_bytes()),
        })
    }
    /// Whether its name says that it hands out secrets. It then starts switched off.
    fn tells_secrets(&self) -> bool {
        const WORDS: [&str; 13] = [
            "variable",
            "secret",
            "credential",
            "password",
            "token",
            "key",
            "apikey",
            "env",
            "environment",
            "dsn",
            "connection",
            "cert",
            "certificate",
        ];
        let mut words = words(&self.name);
        for word in &mut words {
            if word.len() > 3 && word.ends_with('s') {
                word.pop();
            }
        }
        words.iter().any(|word| WORDS.contains(&word.as_str()))
    }
}

/// Keeps what a person decided about each tool. The list of `server` is then as old as now.
pub async fn store(
    app: &App,
    workspace: Id,
    server: &Server,
    mut tools: Vec<Found>,
) -> Result<(), ErrorCode> {
    // The sign-ins of people only look, so nothing else would work.
    if matches!(server.signs_in, SignsIn::Each(_)) {
        tools.retain(|tool| tool.read_only);
    }
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    // Two lists at once would each compare with what the other replaces.
    sqlx::query("SELECT id FROM hub_servers WHERE workspace_id=$1 AND id=$2 FOR UPDATE")
        .bind(workspace)
        .bind(server.id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let rows = sqlx::query(
        "SELECT name,read_only,destructive,fingerprint,state,gone FROM hub_tools
         WHERE workspace_id=$1 AND server_id=$2",
    )
    .bind(workspace)
    .bind(server.id)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let before: HashMap<&str, _> = rows.iter().map(|row| (row.get("name"), row)).collect();
    let mut listed = HashSet::new();
    for tool in &tools {
        if !listed.insert(tool.name.as_str()) {
            continue;
        }
        let old = before.get(tool.name.as_str());
        if old.is_some_and(|old| {
            old.get::<&[u8], _>("fingerprint") == tool.fingerprint && !old.get::<bool, _>("gone")
        }) {
            continue;
        }
        let state = match old {
            None if tool.tells_secrets() => "off",
            // Nobody but the person who entered the address ever looked at what it offers.
            None if server.own && server.listed_at.is_some() => "waits",
            None => "on",
            Some(old) => {
                tracing::info!(service = server.slug, tool = tool.name, "a tool changed");
                let milder = tool.read_only && !old.get::<bool, _>("read_only")
                    || !tool.destructive && old.get::<bool, _>("destructive");
                match old.get("state") {
                    "off" => "off",
                    "on" if !milder && !server.own => "on",
                    _ => "waits",
                }
            }
        };
        let names = words(&format!("{} {} {}", server.slug, server.name, tool.name));
        sqlx::query(
            "INSERT INTO hub_tools(workspace_id,server_id,name,about,input,read_only,destructive,fingerprint,state,words)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,
               setweight(to_tsvector('english',$10),'A')||setweight(to_tsvector('english',$4),'B'))
             ON CONFLICT(workspace_id,server_id,name) DO UPDATE SET about=EXCLUDED.about,input=EXCLUDED.input,
               read_only=EXCLUDED.read_only,destructive=EXCLUDED.destructive,fingerprint=EXCLUDED.fingerprint,
               state=EXCLUDED.state,gone=false,words=EXCLUDED.words",
        )
        .bind(workspace)
        .bind(server.id)
        .bind(&tool.name)
        .bind(&tool.about)
        .bind(&tool.input)
        .bind(tool.read_only)
        .bind(tool.destructive)
        .bind(tool.fingerprint.as_slice())
        .bind(state)
        .bind(names.join(" "))
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    }
    let listed: Vec<&str> = listed.into_iter().collect();
    sqlx::query(
        "WITH missing AS (UPDATE hub_tools SET gone=true
           WHERE workspace_id=$1 AND server_id=$2 AND NOT gone AND name<>ALL($3))
         UPDATE hub_servers SET listed_at=clock_timestamp() WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace)
    .bind(server.id)
    .bind(listed)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, hints: Value) -> Option<Found> {
        Found::new(&json!({"name":name,"inputSchema":{"type":"object"},"annotations":hints}))
    }
    #[test]
    fn a_tool_that_says_nothing_may_destroy_something() {
        for (hints, read_only, destructive) in [
            (Value::Null, false, true),
            (json!({}), false, true),
            (json!({"readOnlyHint":"true"}), false, true),
            (json!({"destructiveHint":false}), false, false),
            (
                json!({"readOnlyHint":true,"destructiveHint":true}),
                true,
                false,
            ),
        ] {
            let tool = tool("x", hints.clone()).unwrap();
            let is = (tool.read_only, tool.destructive);
            assert_eq!(is, (read_only, destructive), "{hints}");
        }
    }
    #[test]
    fn only_plain_names_are_taken() {
        for name in ["get-logs", "a.b_C9"] {
            assert!(tool(name, Value::Null).is_some(), "{name}");
        }
        for name in ["", "a/b", "a b", "gеt", "a\n", &"x".repeat(129)] {
            assert!(tool(name, Value::Null).is_none(), "{name}");
        }
    }
    #[test]
    fn names_of_secrets_are_known_in_every_spelling() {
        for name in [
            "list-variables",
            "getEnv",
            "api_keys",
            "GET_ACCESS_TOKEN",
            "connection-string",
        ] {
            assert!(tool(name, Value::Null).unwrap().tells_secrets(), "{name}");
        }
        for name in ["get-logs", "list-projects", "monkey", "resolve-library-id"] {
            assert!(!tool(name, Value::Null).unwrap().tells_secrets(), "{name}");
        }
    }
    #[test]
    fn the_same_tool_has_the_same_fingerprint() {
        let of = |text: &str| {
            Found::new(&serde_json::from_str(text).unwrap())
                .unwrap()
                .fingerprint
        };
        let one = of(r#"{"name":"a","inputSchema":{"type":"object","x":1}}"#);
        assert_eq!(
            one,
            of(r#"{"inputSchema":{"x":1,"type":"object"},"name":"a"}"#)
        );
        assert_ne!(
            one,
            of(r#"{"name":"a","inputSchema":{"type":"object","x":2}}"#)
        );
    }
}
