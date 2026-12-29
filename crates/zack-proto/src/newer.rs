//! Reading what a newer server says. Our records are closed, so that a wrong input is refused by name.
//! An answer is different: whatever this version does not know is left out, and the rest counts.
use serde::de::DeserializeOwned;
use serde_json::Value;

/// What [`read_reply`] can read.
pub trait Answer: DeserializeOwned + schemars::JsonSchema {}
impl<T: DeserializeOwned + schemars::JsonSchema> Answer for T {}

/// An answer of a server, however much newer it is.
pub fn read_reply<T: Answer>(answer: &Value) -> serde_json::Result<T> {
    T::deserialize(answer).or_else(|_| {
        let schema = schemars::schema_for!(T).to_value();
        let mut known = answer.clone();
        prune(&schema, &[&schema], &mut known);
        T::deserialize(&known)
    })
}

/// The schemas this value may follow, without the variants that it is not.
fn follow<'a>(root: &'a Value, schema: &'a Value, value: &Value, out: &mut Vec<&'a Value>) {
    if let Some(name) = schema["$ref"].as_str() {
        let at = name.strip_prefix('#').and_then(|at| root.pointer(at));
        at.into_iter().for_each(|s| follow(root, s, value, out));
    }
    let all = ["anyOf", "oneOf", "allOf"].map(|k| schema[k].as_array());
    for one in all.into_iter().flatten().flatten() {
        follow(root, one, value, out);
    }
    let other = |(name, field): (&String, &Value)| {
        field
            .get("const")
            .is_some_and(|c| value.get(name).is_some_and(|v| v != c))
    };
    let fields = schema["properties"].as_object();
    if !fields.is_some_and(|all| all.iter().any(other)) {
        out.push(schema);
    }
}
fn prune(root: &Value, schemas: &[&Value], value: &mut Value) {
    let mut fit = vec![];
    schemas
        .iter()
        .for_each(|s| follow(root, s, value, &mut fit));
    match value {
        Value::Object(all) => {
            let closed = |s: &&&Value| s["additionalProperties"] == false;
            // Beside a closed record an open one takes anything.
            let open = |s: &&&Value| s["type"] == "object" && !closed(s);
            if fit.iter().any(|s| closed(&s)) && !fit.iter().any(|s| open(&s)) {
                all.retain(|name, _| fit.iter().any(|s| s["properties"].get(name).is_some()));
            }
            for (name, value) in all {
                let of = fit.iter().filter_map(|s| {
                    let more = || s.get("additionalProperties").filter(|a| a.is_object());
                    s["properties"].get(name).or_else(more)
                });
                let of: Vec<&Value> = of.collect();
                prune(root, &of, value);
            }
        }
        Value::Array(all) => {
            let of: Vec<&Value> = fit.iter().filter_map(|s| s.get("items")).collect();
            all.iter_mut().for_each(|v| prune(root, &of, v));
        }
        _ => {}
    }
}
