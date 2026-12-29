//! `zack crm import`: customers from HubSpot, or from files. It shows what would happen and asks
//! before anything is written. The other operations of the noun go the way of all others.
use crate::{
    client::Client,
    commands,
    error::{Context, Error, Result},
};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    io::{IsTerminal, Write},
    path::PathBuf,
    time::Duration,
};
use zack_proto::{
    CrmImportOutput, ErrorCode, Id, ImportKind, ImportRun, ImportState, ImportWhy, KeyName,
    crm_columns,
    csv::{self, Table},
    phrase,
};

pub const HELP: &str = "zack crm import hubspot --key COLLECTION/NAME [--mails]
                           Bring over everything of a HubSpot account
zack crm import FILE...    Bring over tables: CSV files, or a zip with some of them
zack crm import --go RUN   Go on with one that stopped, or write what was only shown
zack crm import --undo RUN Take a whole run back

  --yes       Write without asking
  --private   Only you see what comes over
  --mails     Mails too. The key needs the right sales-email-read for them

First it only looks: what would be new, what changes, and what cannot come over. Nothing that a
person wrote in Zack is replaced, and nothing comes twice, however often it runs.

";
/// So many lines go into one request, and so many bytes.
const LINES: usize = 500;
const BYTES: usize = 1024 * 1024;
const LARGEST: u64 = 512 * 1024 * 1024;

/// Whether these words are for this file. The rest is an operation with its fields.
pub fn knows(verb: &str, args: &[String]) -> bool {
    let first = args.first().map_or("", String::as_str);
    let ours = ["--go", "--undo", "--key", "--yes", "--private", "--mails"];
    verb == "import"
        && (commands::asks_help(first)
            || ours.contains(&first)
            || !first.is_empty() && !first.starts_with("--"))
}

#[derive(Default)]
struct Asked {
    hubspot: bool,
    files: Vec<PathBuf>,
    key: Option<KeyName>,
    go: Option<Id>,
    undo: Option<Id>,
    yes: bool,
    private: bool,
    mails: bool,
}
fn asked(args: &[String]) -> Result<Asked> {
    let mut asked = Asked::default();
    let mut args = args.iter();
    let run = |value: Option<&String>| {
        let id = value.and_then(|v| v.parse::<Id>().ok());
        id.ok_or_else(|| Error::invalid("Name the run by its id. zack crm import shows them all."))
    };
    while let Some(arg) = args.next() {
        match &**arg {
            "--key" => {
                let name = args.next().and_then(|v| v.parse().ok());
                asked.key =
                    Some(name.ok_or_else(|| Error::invalid("Name the key like tools/HUBSPOT."))?);
            }
            "--go" => asked.go = Some(run(args.next())?),
            "--undo" => asked.undo = Some(run(args.next())?),
            "--yes" => asked.yes = true,
            "--private" => asked.private = true,
            "--mails" => asked.mails = true,
            "hubspot" if asked.files.is_empty() => asked.hubspot = true,
            flag if flag.starts_with("--") => return Err(Error::invalid(HELP.trim_end())),
            file => asked.files.push(file.into()),
        }
    }
    let ways = [
        asked.hubspot,
        !asked.files.is_empty(),
        asked.go.is_some(),
        asked.undo.is_some(),
    ];
    if ways.iter().filter(|w| **w).count() != 1
        || !asked.hubspot && (asked.key.is_some() || asked.mails)
    {
        return Err(Error::invalid(HELP.trim_end()));
    }
    Ok(asked)
}

pub async fn run(client: &Client, args: &[String]) -> Result<()> {
    if args.iter().any(|a| commands::asks_help(a)) {
        return commands::print_line(HELP.trim_end());
    }
    let asked = asked(args)?;
    if let Some(id) = asked.undo {
        let run = step(client, id, "undo").await?;
        let run = follow(client, run).await?;
        return commands::print_line(&told(&run));
    }
    let id = match asked.go {
        Some(id) => {
            let run = step(client, id, "look").await?;
            // Whoever stopped it before it was looked through gets the look now.
            if run.state != ImportState::Ready {
                step(client, id, "write").await?;
            }
            id
        }
        None => begin(client, &asked).await?,
    };
    let look = step(client, id, "look").await?;
    let look = follow(client, look).await?;
    if look.state != ImportState::Ready {
        return commands::print_line(&told(&look));
    }
    commands::print_line(&told(&look))?;
    let any = look.counts.iter().any(|c| c.new + c.changed > 0);
    if !any {
        step(client, id, "undo").await?;
        return commands::print_line("Everything is here already.");
    }
    if !asked.yes && !agreed()? {
        return commands::print_line(&format!(
            "Nothing is written yet. To write it: zack crm import --go {id} --yes"
        ));
    }
    let run = step(client, id, "write").await?;
    let run = follow(client, run).await?;
    commands::print_line(&told(&run))
}
/// Only a person at the keyboard can say yes.
fn agreed() -> Result<bool> {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Ok(false);
    }
    eprint!("Bring this over? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).at("your answer")?;
    let line = line.trim().to_lowercase();
    Ok(["y", "yes", "j", "ja"].contains(&&*line))
}

async fn send(client: &Client, input: Value) -> Result<ImportRun> {
    let out: CrmImportOutput = client.call_op("crm.import", &input, None).await?.parse()?;
    let run = out.runs.into_iter().next();
    run.ok_or_else(|| Error::Network("The server sent an unreadable reply.".into()))
}
async fn step(client: &Client, id: Id, step: &str) -> Result<ImportRun> {
    send(client, json!({"run": {"id": id, "step": step}})).await
}
async fn begin(client: &Client, asked: &Asked) -> Result<Id> {
    let id = Id::new_v4();
    let mut start = json!({"id": id});
    if asked.private {
        start["scope"] = "private".into();
    }
    if asked.hubspot {
        let Some(key) = &asked.key else {
            return Err(Error::invalid(
                "Store a service key of HubSpot once: zack keys set tools/HUBSPOT --host api.hubapi.com\nThen: zack crm import hubspot --key tools/HUBSPOT",
            ));
        };
        start["source"] = "hubspot".into();
        start["key"] = stored(client, key).await?;
        start["mails"] = asked.mails.into();
        send(client, json!({"start": start})).await?;
        return Ok(id);
    }
    // Everything is read before anything starts, so a file that is none leaves nothing behind.
    let mut tables: Vec<(ImportKind, Table)> = vec![];
    for path in &asked.files {
        let size = std::fs::metadata(path).at(path.display())?.len();
        if size > LARGEST {
            return Err(Error::invalid(format!("{} is too large.", path.display())));
        }
        let bytes = std::fs::read(path).at(path.display())?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for table in csv::tables(&name, &bytes).map_err(Error::invalid)? {
            let Some(heads) = table.rows.first().filter(|_| table.rows.len() > 1) else {
                eprintln!("{} is empty.", table.name);
                continue;
            };
            let of = crm_columns::kind(heads);
            let of = of.ok_or_else(|| Error::invalid(format!("Zack does not see what is in {}. A column has to say it, like First name, Company name or Deal name.", table.name)))?;
            tables.push((of, table));
        }
    }
    if tables.is_empty() {
        return Err(Error::invalid("There is nothing in these files."));
    }
    // Companies first, so that contacts and deals find theirs.
    let order = [
        ImportKind::Company,
        ImportKind::Contact,
        ImportKind::Deal,
        ImportKind::Task,
        ImportKind::Note,
    ];
    tables.sort_by_key(|(of, _)| order.iter().position(|o| o == of));
    start["source"] = "csv".into();
    start["zone"] = phrase::zone().into();
    let names: Vec<&str> = tables.iter().map(|(_, t)| &*t.name).collect();
    start["name"] = names
        .join(", ")
        .chars()
        .take(180)
        .collect::<String>()
        .into();
    send(client, json!({"start": start})).await?;
    let all = tables.len();
    // The lines of one kind count through all of its files.
    let mut firsts = [0usize; 5];
    for (n, (of, table)) in tables.iter().enumerate() {
        let first = &mut firsts[order.iter().position(|o| o == of).unwrap_or_default()];
        let (heads, lines) = (&table.rows[0], &table.rows[1..]);
        let mut parts = parts(heads.len(), lines).peekable();
        while let Some(part) = parts.next() {
            let last = n + 1 == all && parts.peek().is_none();
            let lines = part.len();
            let rows = json!({"id": id, "of": of, "columns": heads, "rows": part, "first": *first, "last": last});
            send(client, json!({"rows": rows})).await?;
            *first += lines;
            progress(&format!("{}: {} lines", table.name, first));
        }
        eprintln!();
    }
    Ok(id)
}
/// Lines in portions that fit into a request. A cell too many has no head, so it says nothing.
fn parts(width: usize, lines: &[Vec<String>]) -> impl Iterator<Item = Vec<&[String]>> {
    let mut rest = lines;
    std::iter::from_fn(move || {
        let (mut part, mut size) = (vec![], 0);
        while let Some((line, more)) = rest.split_first() {
            size += line.iter().map(|c| c.len() + 4).sum::<usize>();
            if !part.is_empty() && (part.len() == LINES || size > BYTES) {
                break;
            }
            part.push(&line[..line.len().min(width)]);
            rest = more;
        }
        (!part.is_empty()).then_some(part)
    })
}
/// The key as it is stored now.
async fn stored(client: &Client, key: &KeyName) -> Result<Value> {
    let found = client.call_op("key.get", &json!({"ref": key}), None).await;
    let missing = || {
        Error::invalid(format!(
            "There is no key {key} for you. Store it once: zack keys set {key} --host api.hubapi.com"
        ))
    };
    let mut data = found
        .map_err(|e| {
            if e.api_code() == Some(ErrorCode::NotFound) {
                missing()
            } else {
                e
            }
        })?
        .body["data"]
        .take();
    Some(data["key_ref"].take())
        .filter(Value::is_object)
        .ok_or_else(missing)
}

fn progress(text: &str) {
    if std::io::stderr().is_terminal() {
        eprint!("\r\x1b[K{text}");
        let _ = std::io::stderr().flush();
    }
}
/// Waits until somebody has to do something, and says meanwhile how far it is.
async fn follow(client: &Client, mut run: ImportRun) -> Result<ImportRun> {
    let mut said = String::new();
    loop {
        let works = matches!(
            run.state,
            ImportState::Reading | ImportState::Writing | ImportState::Undoing
        );
        if !works {
            progress("");
            return Ok(run);
        }
        let now = match &run.waits {
            Some(wait) => wait.clone(),
            None => {
                let (all, done) = run
                    .counts
                    .iter()
                    .fold((0, 0), |(all, done), c| (all + c.all, done + c.done));
                match run.state {
                    ImportState::Reading if done == 0 => format!("Reading: {all}"),
                    ImportState::Reading => format!("Looking: {done} of {all}"),
                    ImportState::Writing => format!("Writing: {done} of {all}"),
                    _ => format!("Taking back: {all}"),
                }
            }
        };
        if now != said {
            // Without a screen only what somebody has to know is a line.
            if run.waits.is_some() && !std::io::stderr().is_terminal() {
                eprintln!("{now}");
            }
            progress(&now);
            said = now;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        run = step(client, run.id, "look").await?;
    }
}

fn name(of: ImportKind, n: u32) -> &'static str {
    match (of, n) {
        (ImportKind::Contact, 1) => "contact",
        (ImportKind::Contact, _) => "contacts",
        (ImportKind::Company, 1) => "company",
        (ImportKind::Company, _) => "companies",
        (ImportKind::Deal, 1) => "deal",
        (ImportKind::Deal, _) => "deals",
        (ImportKind::Note, 1) => "activity",
        (ImportKind::Note, _) => "activities",
        (ImportKind::Task, 1) => "task",
        (ImportKind::Task, _) => "tasks",
        (ImportKind::Pipeline, 1) => "pipeline",
        (ImportKind::Pipeline, _) => "pipelines",
        (ImportKind::Field, 1) => "own field",
        (ImportKind::Field, _) => "own fields",
    }
}
/// How a run stands, for a person at a terminal.
fn told(run: &ImportRun) -> String {
    let id = run.id;
    let mut out = String::new();
    if let Some(wait) = &run.waits {
        let _ = writeln!(out, "{wait}");
    }
    let shown = match run.state {
        ImportState::Undone => {
            let _ = writeln!(
                out,
                "The import is taken back. What somebody changed since is still here."
            );
            false
        }
        ImportState::Stopped | ImportState::Failed => {
            let _ = writeln!(
                out,
                "It stopped. To go on: zack crm import --go {id}\nTo take it back: zack crm import --undo {id}"
            );
            false
        }
        ImportState::Done => {
            let _ = writeln!(out, "Done. To take it back: zack crm import --undo {id}");
            true
        }
        _ => true,
    };
    if shown {
        for c in run.counts.iter().filter(|c| c.all > 0) {
            let _ = write!(out, "{:>7} {:<11}", c.all, name(c.of, c.all));
            let parts = [
                (c.new, "new"),
                (c.changed, "changed"),
                (c.same, "as they are"),
                (c.left_out, "stay out"),
            ];
            let parts: Vec<String> = parts
                .iter()
                .filter(|(n, _)| *n > 0)
                .map(|(n, what)| format!("{n} {what}"))
                .collect();
            let _ = writeln!(out, "{}", parts.join(", "));
        }
        let away: Vec<&str> = run
            .columns
            .iter()
            .filter(|c| c.field == "-" && c.samples.as_ref().is_some_and(|s| !s.is_empty()))
            .map(|c| &*c.column)
            .collect();
        if !away.is_empty() && run.state == ImportState::Ready {
            let some: Vec<&str> = away.iter().copied().take(12).collect();
            let more = if away.len() > some.len() {
                format!(" and {} more", away.len() - some.len())
            } else {
                String::new()
            };
            let _ = writeln!(out, "These columns stay out: {}{more}.", some.join(", "));
        }
        let nobody: Vec<String> = run
            .people
            .iter()
            .filter(|p| p.is.is_none() && p.records > 0)
            .map(|p| format!("{} ({})", p.name, p.records))
            .collect();
        if !nobody.is_empty() {
            let _ = writeln!(
                out,
                "Nobody here is: {}. Their records come without an owner.",
                nobody.join(", ")
            );
        }
    }
    let mut same: Vec<(&str, u32)> = vec![];
    for problem in &run.problems {
        match same.iter_mut().find(|(says, _)| *says == problem.says) {
            Some((_, n)) => *n += 1,
            None => same.push((&problem.says, 1)),
        }
    }
    for (says, n) in same.iter().take(20) {
        let times = if *n > 1 {
            format!(" ({n} times)")
        } else {
            String::new()
        };
        let _ = writeln!(out, "- {says}{times}");
    }
    let told = run.problems.len() as u32;
    if run.problems_count > told {
        let _ = writeln!(out, "- and {} more", run.problems_count - told);
    }
    if run.state == ImportState::Ready
        && run
            .problems
            .iter()
            .any(|p| p.why == Some(ImportWhy::AdminOnly))
    {
        let _ = writeln!(
            out,
            "The command line is an agent of yours, and agents make no own fields and no pipelines. An admin can make them in Zack first, or do this import in the window, where they come along."
        );
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }
    #[test]
    fn files_and_accounts_are_for_us_and_fields_are_not() {
        for ours in [
            "hubspot --key tools/HUBSPOT",
            "a.csv b.csv",
            "--undo x",
            "--help",
            "--yes a.csv",
        ] {
            assert!(knows("import", &words(ours)), "{ours}");
        }
        for theirs in ["", "--run x", "--start {}"] {
            assert!(!knows("import", &words(theirs)), "{theirs}");
        }
        assert!(!knows("setup", &words("a.csv")));
    }
    #[test]
    fn one_way_at_a_time() {
        let id = Id::new_v4();
        assert!(
            asked(&words("hubspot --key tools/HUBSPOT --mails"))
                .unwrap()
                .mails
        );
        assert_eq!(asked(&words("a.csv --yes b.csv")).unwrap().files.len(), 2);
        assert_eq!(
            asked(&words(&format!("--undo {id}"))).unwrap().undo,
            Some(id)
        );
        for wrong in [
            "",
            "--yes",
            "hubspot a.csv",
            "a.csv --key tools/X",
            "a.csv --mails",
            "--undo",
            "--undo x",
            "hubspot --key nothing",
            "a.csv --what",
        ] {
            assert!(asked(&words(wrong)).is_err(), "{wrong}");
        }
    }
    #[test]
    fn lines_go_in_portions() {
        let line = |cell: &str| vec![cell.to_owned(), "2".into(), "too much".into()];
        let lines: Vec<_> = (0..1001).map(|n| line(&n.to_string())).collect();
        let all: Vec<_> = parts(2, &lines).collect();
        assert_eq!(all.iter().map(Vec::len).collect::<Vec<_>>(), [500, 500, 1]);
        assert_eq!(all[2][0], ["1000", "2"]);
        // A line that is larger than a portion goes alone.
        let lines = vec![line("a"), line(&"x".repeat(BYTES)), line("b")];
        assert_eq!(
            parts(3, &lines).map(|p| p.len()).collect::<Vec<_>>(),
            [1, 1, 1]
        );
        assert_eq!(parts(3, &[]).count(), 0);
    }
}
