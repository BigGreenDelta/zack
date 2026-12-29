//! A tool call as one verb and a short object. This is all that leaves the computer, so it is made
//! only of what is named here: a file below the session's folder, or a program and a word like `test`.
//! No argument, no pattern, no address and nothing that a tool returned.
//!
//! The names of the tools and where a call has its file are ported from hcom (MIT, see
//! THIRD-PARTY-NOTICES.md): `transcript/shared.rs`, `hooks/family.rs` and `integration_spec.rs`.
use serde_json::Value;
use std::path::{Component, Path, PathBuf};
use zack_proto::now::{Doing, OBJECT, Verb};

/// `dirs` are the folders that a file is shown relative to, the first one that has it.
pub fn of(tool: &str, input: &Value, dirs: &[Option<PathBuf>]) -> Doing {
    let edit = |path: Option<&str>| Doing {
        verb: Verb::Edit,
        object: path.and_then(|path| file(path, dirs)),
    };
    let only = |verb| Doing { verb, object: None };
    match tool {
        "Bash" | "PowerShell" | "bash" | "shell" | "shell_command" | "exec_command" => {
            let (words, script) = command(input);
            // Codex can apply a patch through its shell.
            if let Some(path) = script.and_then(patched) {
                return edit(Some(path));
            }
            Doing {
                verb: Verb::Run,
                object: script.map_or(words, program),
            }
        }
        // A script of its own language, in Codex's code mode.
        "exec" => only(Verb::Run),
        "Read" | "NotebookRead" | "read" | "read_file" | "view_image" => Doing {
            verb: Verb::Read,
            object: path(input).and_then(|path| file(path, dirs)),
        },
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" | "edit" | "write" | "write_file" => {
            edit(path(input))
        }
        "apply_patch" => {
            let text = input.as_str().or_else(|| input["input"].as_str());
            edit(text.and_then(patched))
        }
        "Grep" | "Glob" | "LS" | "grep" | "glob" | "grep_files" | "list_dir" => only(Verb::Search),
        "WebFetch" | "WebSearch" | "webfetch" | "websearch" | "web_search" => only(Verb::Web),
        "Task" | "Agent" | "subagent" | "spawn_agent" => only(Verb::Delegate),
        _ => {
            let mut parts = tool.split("__");
            let zack = parts.next() == Some("mcp") && parts.next() == Some("zack");
            only(if zack { Verb::Zack } else { Verb::Tool })
        }
    }
}

fn path(input: &Value) -> Option<&str> {
    let keys = ["file_path", "notebook_path", "path", "file"];
    keys.iter()
        .find_map(|key| input[key].as_str())
        .filter(|path| !path.is_empty())
}
/// The first file of a patch.
fn patched(text: &str) -> Option<&str> {
    const MARKS: [&str; 3] = ["*** Update File: ", "*** Add File: ", "*** Delete File: "];
    let begins = |line: &&str| line.contains("*** Begin Patch");
    let mut lines = text.lines().skip_while(|line| !begins(line));
    let path = lines.find_map(|line| MARKS.iter().find_map(|mark| line.strip_prefix(mark)));
    path.map(str::trim).filter(|path| !path.is_empty())
}
/// A file relative to the folder of the session. One outside is only its name.
fn file(path: &str, dirs: &[Option<PathBuf>]) -> Option<String> {
    let path = Path::new(path);
    let below = dirs.iter().flatten().find_map(|dir| {
        // Everything is below the root, and that says nothing.
        let real = dir.components().any(|c| matches!(c, Component::Normal(_)));
        path.strip_prefix(dir).ok().filter(|_| real)
    });
    let inside = below.or_else(|| path.is_relative().then_some(path));
    let parts = |path: &Path| -> Option<Vec<String>> {
        let parts = path.components().filter(|c| *c != Component::CurDir);
        let name = |c: Component| match c {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        };
        parts.map(name).collect()
    };
    let name = || Some(vec![path.file_name()?.to_string_lossy().into_owned()]);
    let mut parts = inside.and_then(parts).filter(|p| !p.is_empty());
    let mut parts = parts.take().or_else(name)?;
    let long =
        |parts: &[String]| parts.iter().map(|p| p.chars().count() + 1).sum::<usize>() > OBJECT;
    let mut cut = false;
    while parts.len() > 1 && long(&parts) {
        parts.remove(0);
        cut = true;
    }
    if long(&parts) {
        let name: String = parts[0].chars().take(OBJECT - 1).collect();
        parts = vec![format!("{name}…")];
    } else if cut && parts.iter().map(|p| p.chars().count() + 1).sum::<usize>() + 1 < OBJECT {
        parts.insert(0, "…".into());
    }
    let text = parts.join("/");
    (!text.chars().any(char::is_control)).then_some(text)
}

/// The script of a shell call. Some clients give the words of the command instead, and then the
/// program of those comes first.
fn command(input: &Value) -> (Option<String>, Option<&str>) {
    let given = ["command", "cmd"].iter().find_map(|key| input.get(key));
    let Some(words) = given.and_then(Value::as_array) else {
        return (None, given.and_then(Value::as_str));
    };
    let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
    match words[..] {
        [_, "-lc" | "-c" | "-Command", script] => (None, Some(script)),
        ["apply_patch", patch] => (None, Some(patch)),
        _ => {
            let plain = |w: &&str| w.chars().all(is_plain);
            let first = words.iter().take_while(|w| plain(w));
            let words = first.map(|w| (*w).to_owned()).collect::<Vec<_>>();
            (named(&words), None)
        }
    }
}

/// What may follow the program, and nothing else may.
const WORDS: &[&str] = &[
    "add",
    "apply",
    "bench",
    "build",
    "check",
    "checkout",
    "ci",
    "clean",
    "clippy",
    "clone",
    "commit",
    "compose",
    "deploy",
    "dev",
    "diff",
    "doc",
    "down",
    "exec",
    "fetch",
    "fmt",
    "format",
    "generate",
    "install",
    "issue",
    "lint",
    "log",
    "logs",
    "merge",
    "migrate",
    "plan",
    "pr",
    "publish",
    "pull",
    "push",
    "rebase",
    "release",
    "restart",
    "restore",
    "run",
    "serve",
    "show",
    "start",
    "stash",
    "status",
    "stop",
    "switch",
    "sync",
    "test",
    "typecheck",
    "up",
    "update",
    "upgrade",
    "watch",
    "worktree",
];
/// These only prepare what comes after them.
const BEFORE: &[&str] = &[
    "cd", "echo", "export", "popd", "printf", "pushd", "set", "sleep", "source", "true", "unset",
];
/// These run what stands behind them.
const AROUND: &[&str] = &["command", "env", "exec", "nice", "nohup", "sudo", "time"];
/// Parts of the shell's language, not programs.
const LANGUAGE: &[&str] = &[
    "case", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in", "select",
    "then", "until", "while",
];

fn is_plain(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '.' | '_' | '+' | '-' | '/' | '=' | ':' | ',' | '@' | '%')
}
/// The first program of a script that does something, with the words after it that are on the list.
/// Whatever is not certain ends the search: a word that only looks like a program can be a secret.
fn program(script: &str) -> Option<String> {
    let mut prepares = None;
    for words in commands(script) {
        let name = named(&words)?;
        let first = name.split(' ').next().unwrap_or_default();
        if !BEFORE.contains(&first) {
            return Some(name);
        }
        prepares = prepares.or(Some(name));
    }
    prepares
}
/// The commands of a script up to the first place where the rest cannot be read for certain. A word
/// with a quote or anything special in it is empty: it is there, and nobody says what it is. Only of a
/// variable that is set the name stays.
fn commands(script: &str) -> Vec<Vec<String>> {
    let (mut all, mut words) = (vec![], vec![]);
    let (mut word, mut odd, mut open) = (String::new(), false, false);
    // Behind an arrow come files, and they are no words of the command.
    let mut files = false;
    let mut chars = script.chars().peekable();
    macro_rules! end_word {
        () => {
            let text = std::mem::take(&mut word);
            let odd = std::mem::take(&mut odd);
            if std::mem::take(&mut open) && !files {
                words.push(match text.split_once('=') {
                    Some((name, _)) if odd && is_name(name) => format!("{name}="),
                    _ if odd => String::new(),
                    _ => text,
                });
            }
        };
    }
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' => {
                end_word!();
            }
            '\n' | ';' | '|' | '&' => {
                end_word!();
                files = false;
                if !words.is_empty() {
                    all.push(std::mem::take(&mut words));
                }
            }
            '\\' if chars.peek() == Some(&'\n') => {
                chars.next();
            }
            '\\' => {
                (odd, open) = (true, true);
                chars.next();
            }
            '\'' => {
                (odd, open) = (true, true);
                if !chars.any(|c| c == '\'') {
                    return all;
                }
            }
            '"' => {
                (odd, open) = (true, true);
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => drop(chars.next()),
                        // Something runs inside, with quotes of its own.
                        Some('`') | None => return all,
                        Some('$') if chars.peek() == Some(&'(') => return all,
                        Some(_) => {}
                    }
                }
            }
            '<' | '>' => {
                end_word!();
                files = true;
                if c == '<' && chars.peek() == Some(&'<') {
                    // A text follows in the next lines.
                    all.push(words);
                    return all;
                }
                // `2>&1` is no end of the command.
                chars.next_if_eq(&'&');
            }
            '#' if !open => {
                // The rest of the line is a remark.
                while chars.next_if(|c| *c != '\n').is_some() {}
            }
            '`' | '(' | ')' | '{' | '}' => return all,
            '$' if chars.peek() == Some(&'(') => return all,
            c => {
                open = true;
                odd |= !is_plain(c);
                // Of an odd word only the start is known.
                if !odd {
                    word.push(c);
                }
            }
        }
    }
    end_word!();
    all.push(words);
    all
}
/// The name of a variable.
fn is_name(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
/// The program that these words start, by its name alone.
fn named(words: &[String]) -> Option<String> {
    let sets = |word: &str| word.split_once('=').is_some_and(|(name, _)| is_name(name));
    let time = |word: &str| {
        let digits = word.trim_end_matches(['s', 'm', 'h']);
        !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
    };
    let mut words = words.iter().map(String::as_str).peekable();
    let mut program;
    loop {
        program = words.find(|word| !sets(word))?;
        if program == "timeout" && words.next_if(|word| time(word)).is_some() {
            continue;
        }
        let more = words
            .peek()
            .is_some_and(|w| !w.starts_with('-') && !w.is_empty());
        if !AROUND.contains(&program) || !more {
            break;
        }
    }
    let name = program.rsplit('/').next().unwrap_or_default();
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-');
    let digits = name.chars().filter(char::is_ascii_digit).count();
    let known = (1..=24).contains(&name.len())
        && name.chars().all(fits)
        && !name.starts_with('-')
        // A key that somebody pasted has more of them than a program.
        && (name.len() < 12 || digits < 4)
        && !LANGUAGE.contains(&name);
    if !known {
        return None;
    }
    let more = words.take_while(|word| WORDS.contains(word)).take(2);
    Some([name].into_iter().chain(more).collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_command_is_its_program_and_never_an_argument() {
        for (script, says) in [
            ("cargo test -p zack-core --locked one_test", "cargo test"),
            ("cd /till && cargo clippy", "cargo clippy"),
            ("cd /till\ncargo fmt", "cargo fmt"),
            ("git push origin main", "git push"),
            ("git -C /secret status", "git"),
            ("npm run build", "npm run build"),
            ("npm run hunter2", "npm run"),
            ("docker compose up -d", "docker compose up"),
            ("/usr/local/bin/pytest -k hunter2", "pytest"),
            ("sudo -u hunter2 ls", "sudo"),
            ("sudo systemctl restart hunter2", "systemctl restart"),
            ("KEY=hunter2 curl -H 'Authorization: hunter2' x", "curl"),
            ("KEY=\"hunter2 hunter2\" curl x", "curl"),
            ("KEY='a' OTHER=\"b \\\" hunter2\" make", "make"),
            ("env KEY=hunter2 make install", "make install"),
            ("KEY=$HUNTER2 timeout 60s cargo test hunter2", "cargo test"),
            ("timeout -k 5 60 hunter2", "timeout"),
            ("cat > hunter2 <<'EOF'\nhunter2\nEOF", "cat"),
            ("echo hunter2 2>&1 | grep hunter2", "grep"),
            ("echo hunter2", "echo"),
            ("# hunter2 hunter2\nls", "ls"),
            ("cargo \\\n  build", "cargo build"),
            ("curl -d @hunter2 'it''s'; hunter2", "curl"),
        ] {
            assert_eq!(program(script).as_deref(), Some(says), "{script}");
        }
        // Better nothing than a word that could be anything.
        for script in [
            "KEY=$(cat hunter2) curl x",
            "KEY=`cat hunter2` curl x",
            "KEY=\"$(echo \"a hunter2\")\" curl",
            "$HUNTER2",
            "a\"x\"B=c hunter2",
            "=x hunter2",
            "'hunter2 x'",
            "\"hunter2\"",
            "(hunter2)",
            "for hunter2 in a; do hunter2; done",
            "sk-proj-0123456789",
            "aVeryLongWordThatIsMoreLikelyAKeyThanAProgram",
            "cd /till && 'hunter2'",
            "KEY='hunter2",
            "",
            " ; ; ",
        ] {
            let said = program(script);
            assert!(
                matches!(said.as_deref(), None | Some("cd")),
                "{script}: {said:?}"
            );
        }
    }
    #[test]
    fn a_file_is_shown_from_the_folder_of_the_session() {
        let dirs = [Some("/till".into()), Some("/till/work".into())];
        let long = format!("/till/{}/src/auth.rs", "deep/".repeat(20));
        let name = "n".repeat(100);
        for (path, says) in [
            ("/till/src/auth.rs", "src/auth.rs"),
            ("./src/auth.rs", "src/auth.rs"),
            ("/home/ada/private/notes.md", "notes.md"),
            ("../private/notes.md", "notes.md"),
            ("/till", "till"),
        ] {
            assert_eq!(file(path, &dirs).as_deref(), Some(says), "{path}");
        }
        assert_eq!(file("/home/ada/x.rs", &[Some("/".into())]).unwrap(), "x.rs");
        for path in [&long, &name] {
            let shown = file(path, &dirs).unwrap();
            assert!(shown.chars().count() <= OBJECT, "{shown}");
        }
        assert!(file(&long, &dirs).unwrap().ends_with("deep/src/auth.rs"));
        assert_eq!(file("a\nb", &dirs), None);
        assert_eq!(file("/", &dirs), None);
    }
    #[test]
    fn every_tool_has_a_verb_and_tells_nothing_else() {
        let secret = "hunter2";
        let patch = "*** Begin Patch\n*** Update File: src/a.rs\n+hunter2\n*** End Patch";
        let shell = format!("apply_patch <<'EOF'\n{patch}\nEOF");
        for (tool, input, verb, object) in [
            (
                "shell",
                json!({"command":["bash","-lc","cargo test"]}),
                Verb::Run,
                Some("cargo test"),
            ),
            (
                "shell",
                json!({"command":["git","push",secret]}),
                Verb::Run,
                Some("git push"),
            ),
            (
                "shell",
                json!({"command":["apply_patch",patch]}),
                Verb::Edit,
                Some("src/a.rs"),
            ),
            (
                "exec_command",
                json!({"cmd":shell}),
                Verb::Edit,
                Some("src/a.rs"),
            ),
            ("apply_patch", json!(patch), Verb::Edit, Some("src/a.rs")),
            (
                "NotebookEdit",
                json!({"notebook_path":"/till/n.ipynb"}),
                Verb::Edit,
                Some("n.ipynb"),
            ),
            (
                "Grep",
                json!({"pattern":secret,"path":secret}),
                Verb::Search,
                None,
            ),
            ("WebFetch", json!({"url":secret}), Verb::Web, None),
            ("Agent", json!({"prompt":secret}), Verb::Delegate, None),
            (
                "mcp__zack__zack_write",
                json!({"title":secret}),
                Verb::Zack,
                None,
            ),
            ("mcp__zackery__x", json!({}), Verb::Tool, None),
            (secret, json!({"file_path":secret}), Verb::Tool, None),
            ("Read", json!(null), Verb::Read, None),
            ("Bash", json!({"command":7}), Verb::Run, None),
        ] {
            let doing = of(tool, &input, &[Some("/till".into())]);
            assert_eq!(
                (doing.verb, doing.object.as_deref()),
                (verb, object),
                "{tool}"
            );
            assert!(doing.plain());
        }
    }
}
