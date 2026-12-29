use serde_json::{Value, json};
use zack_proto::{OpsInput, WebAccess, ops_for_agents, parts::Part};

fn ask(name: &str, output: bool, off: &[Part]) -> Option<Value> {
    let input: OpsInput = serde_json::from_value(json!({"name":name,"output":output})).unwrap();
    ops_for_agents(&input, WebAccess::None, off)
}

#[test]
fn crm_save_fits_one_read_per_part() {
    let root = ask("crm.save", false, &[]).unwrap();
    eprintln!("crm.save {}", root.to_string().len());
    assert!(root.to_string().len() < 2900);
    for part in ["view", "pipeline", "field", "settings"] {
        let read = format!("crm.save.{part}");
        assert!(root.to_string().contains(&read));
        assert!(ask(&read, false, &[Part::Contacts]).is_none());
        for output in [false, true] {
            let item = ask(&read, output, &[]).unwrap();
            let side = if output { "output" } else { "input" };
            eprintln!("{read} {side} {}", item.to_string().len());
            assert_eq!(item["name"], "crm.save");
            assert!(item[side]["properties"][part].is_object());
            assert!(item.to_string().len() < 2900, "{item}");
        }
    }
    assert!(ask("crm.save.unknown", false, &[]).is_none());
}

#[test]
fn an_import_is_read_in_parts_that_stay_small() {
    let root = ask("crm.import", false, &[]).unwrap();
    for part in ["start", "rows", "run"] {
        let read = format!("crm.import.{part}");
        assert!(root["parts"].as_array().unwrap().contains(&json!(read)));
        assert!(ask(&read, false, &[Part::Contacts]).is_none());
        let input = ask(&read, false, &[]).unwrap();
        assert_eq!(input["input"]["required"], json!([part]));
        for item in [input, ask(&read, true, &[]).unwrap()] {
            assert_eq!(item["name"], "crm.import");
            let long = item.to_string().len();
            assert!(long < 2900, "{read} {long} {item}");
        }
    }
    assert!(ask("crm.import.undo", false, &[]).is_none());
}
