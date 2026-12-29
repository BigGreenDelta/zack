//! What an agent may send to the driver. A list of what is allowed, so that whatever a later driver
//! learns is refused until somebody looks at it here.
use serde_json::{Map, Value};
use zack_proto::screen::ScreenTool;

/// What `computer` takes without touching anything.
const LOOKING: [&str; 10] = [
    "view",
    "window",
    "query",
    "format",
    "quality",
    "max_width",
    "image_only",
    "wait_ms",
    "wait_for",
    "replay",
];
/// Twice is how a person ends all this, and nobody can tell whose press it was.
const ONE_ESCAPE: &str = "Press escape once in a call, and look before you press it again. Twice in a row is how a person stops you.";
/// `act`: the person allowed more than looking.
pub fn check(tool: ScreenTool, args: &Map<String, Value>, act: bool) -> Result<(), String> {
    let (looking, acting): (&[&str], &[&str]) = match tool {
        ScreenTool::Apps => (&["select"], &["launch", "focus"]),
        ScreenTool::Computer => (&LOOKING, &["actions"]),
    };
    for field in args.keys().map(String::as_str) {
        if looking.contains(&field) || act && acting.contains(&field) {
            continue;
        }
        return Err(match acting.contains(&field) {
            true => format!(
                "Your person lets you look here and nothing else, so {field} does not work. Tell them what you would do."
            ),
            false => format!("{} does not take {field}.", tool.as_str()),
        });
    }
    match escapes(args) {
        0 | 1 => Ok(()),
        _ => Err(ONE_ESCAPE.into()),
    }
}
fn escapes(args: &Map<String, Value>) -> usize {
    let actions = args.get("actions").and_then(Value::as_array);
    let pressed = |action: &&Value| {
        let key = action["key"].as_str().unwrap_or_default();
        key.eq_ignore_ascii_case("escape") || key.eq_ignore_ascii_case("esc")
    };
    actions.map_or(0, |all| all.iter().filter(pressed).count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn may(tool: ScreenTool, args: Value, act: bool) -> bool {
        check(tool, args.as_object().unwrap(), act).is_ok()
    }
    #[test]
    fn who_looks_touches_nothing() {
        use ScreenTool::{Apps, Computer};
        for (tool, args) in [
            (Apps, json!({})),
            (Apps, json!({"select":7})),
            (Computer, json!({})),
            (
                Computer,
                json!({"view":1,"query":"Save","wait_for":"change"}),
            ),
        ] {
            assert!(may(tool, args.clone(), false), "{args}");
            assert!(may(tool, args, true));
        }
        for (tool, args) in [
            (Apps, json!({"launch":"Mail"})),
            (Apps, json!({"focus":true})),
            (Computer, json!({"view":1,"actions":[]})),
            (Computer, json!({"view":1,"actions":[{"hover":[1,1]}]})),
        ] {
            assert!(!may(tool, args.clone(), false), "{args}");
            assert!(may(tool, args, true));
        }
    }
    #[test]
    fn nobody_sends_what_is_not_known_here() {
        for act in [false, true] {
            assert!(!may(ScreenTool::Computer, json!({"foreground":true}), act));
            assert!(!may(ScreenTool::Apps, json!({"Select":7}), act));
        }
    }
    #[test]
    fn an_agent_presses_escape_once_in_a_call() {
        let once = json!({"actions":[{"key":"escape"},{"key":"enter"},{"insert":"escape"}]});
        assert!(may(ScreenTool::Computer, once, true));
        let twice = json!({"actions":[{"key":"escape"},{"key":"Escape"}]});
        assert!(!may(ScreenTool::Computer, twice, true));
    }
}
