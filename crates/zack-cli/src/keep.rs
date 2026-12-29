//! A person takes messages out of their own threads in T3 Code into the wiki. They choose the thread
//! and each message, see the page before it leaves the computer, and get it as a suggestion that
//! only they and their agents see. Nothing here runs by itself or for an agent.
use crate::{
    client::Client,
    error::{Context, Error, Result},
    os, runner, seat, t3,
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    io::{BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
};
use t3::{From, Listed, Message, Thread};
use unicode_normalization::UnicodeNormalization;
use zack_proto::{Id, secrets};

/// So many threads fit on a screen. A word finds the others.
const SHOWN: usize = 30;
/// Zack takes pages up to 256 KiB.
const MOST: usize = 250 * 1024;
const NOTHING: &str = "Nothing was sent.";

pub async fn run(client: &Client, project: &str) -> Result<String> {
    let (input, output) = (std::io::stdin(), std::io::stdout());
    if !input.is_terminal() || !output.is_terminal() || seat::of_shell().is_some() {
        return Err(Error::invalid(
            "Only a person chooses what goes from their threads into Zack. Run this in your own terminal.",
        ));
    }
    let home = os::home().map(|home| t3::folder(Path::new(&home)));
    let home = t3::moved()
        .or(home)
        .ok_or_else(|| Error::invalid("no home folder"))?;
    let folder = std::env::current_dir().at("this folder")?;
    choose(
        client,
        project,
        home,
        None,
        &folder,
        &mut input.lock(),
        &mut output.lock(),
    )
    .await
}

/// The same with any input and output, and with the `t3` in `programs` if it is there.
pub async fn choose(
    client: &Client,
    project: &str,
    home: PathBuf,
    programs: Option<&Path>,
    folder: &Path,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> Result<String> {
    let project = runner::project(client, project).await?;
    let threads = t3::threads(&home, programs, folder).await.ok_or_else(|| {
        Error::invalid(format!(
            "{} does not run, or has no project for {}. Start it, go to the folder of the project and run this again.",
            t3::NAME,
            folder.display()
        ))
    })?;
    let mut ask = |question: &str| -> Result<Option<String>> {
        write!(output, "{question}")
            .and_then(|()| output.flush())
            .at("the terminal")?;
        let mut line = String::new();
        input.read_line(&mut line).at("the terminal")?;
        let line = line.trim();
        Ok((!line.is_empty()).then(|| line.to_owned()))
    };

    let mut word = String::new();
    let one = loop {
        let fits = |one: &&Listed| one.title.to_lowercase().contains(&word);
        let found: Vec<&Listed> = threads.iter().filter(fits).collect();
        let mut text = String::from("\n");
        for (n, one) in found.iter().take(SHOWN).enumerate() {
            text += &format!(
                "{:>4}  {}  {}\n",
                n + 1,
                one.day,
                brief(&safe(&one.title).0, 80)
            );
        }
        text += &match found.len() {
            0 => "No thread has that in its title.\n".into(),
            n if n > SHOWN => format!("      {} older ones\n", n - SHOWN),
            _ => String::new(),
        };
        text += "Which thread? Its number, or a word from its title: ";
        let Some(said) = ask(&text)? else {
            return Ok(NOTHING.into());
        };
        let number = said.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        match number.and_then(|n| found.iter().take(SHOWN).nth(n)) {
            Some(one) => break *one,
            None => word = said.to_lowercase(),
        }
    };
    let thread = Thread {
        id: one.id.clone(),
        home,
    };
    let all = thread.messages(programs).await.ok_or_else(|| {
        Error::invalid(format!(
            "{} does not show this thread. Try again.",
            t3::NAME
        ))
    })?;

    let mut text = String::from("\n");
    for (n, message) in all.iter().enumerate() {
        text += &format!(
            "{:>4}  {}: {}\n",
            n + 1,
            message.from.name(),
            brief(&safe(&message.text).0, 160)
        );
    }
    text += "Which messages? For example 2 5-8: ";
    let chosen = loop {
        let Some(said) = ask(&text)? else {
            return Ok(NOTHING.into());
        };
        match numbers(&said, all.len()) {
            Some(chosen) => break chosen,
            None => text = format!("Numbers from 1 to {}, for example 2 5-8: ", all.len()),
        }
    };
    let name = brief(&safe(&one.title).0, 180);
    let title = match ask(&format!("Title of the page [{name}]: "))? {
        Some(title) => brief(&title, 180),
        None => name.clone(),
    };

    let place = thread.place().await;
    let from = place
        .as_ref()
        .map_or(String::new(), |t3| format!(" on {}", brief(&t3.label, 100)));
    let count = format!("{} of {} messages", chosen.len(), all.len());
    let source = match &place {
        Some(t3) => format!("[{}]({})", name.replace(['[', ']'], " "), t3.link()),
        None => name.clone(),
    };
    let today = crate::now().format("%Y-%m-%d");
    // In front, where nothing that a message leaves open can swallow it.
    let mut page = format!(
        "Source: the thread {source} in {}{from}. {count}, word for word, taken over on {today}.\n",
        t3::NAME
    );
    let mut removed = 0;
    for n in &chosen {
        let Message { from, text } = &all[n - 1];
        let (text, found) = safe(text.trim());
        removed += found;
        page += &format!("\n**{}**\n\n{text}\n", from.name());
    }
    if page.len() > MOST {
        return Err(Error::invalid(
            "That is more than one page can hold. Choose fewer messages.",
        ));
    }
    let mut last = format!("\n{title}\n\n{}\n", plain(&page));
    if removed > 0 {
        last += &format!("{removed} of it looked like a secret and stays here.\n");
    }
    last += "Zack gets this as a suggestion. Only you and your agents see it, also after you accept it, until you share the page. Send it? yes or no: ";
    let yes = ask(&last)?.is_some_and(|said| ["yes", "y"].contains(&&*said.to_lowercase()));
    if !yes {
        return Ok(NOTHING.into());
    }
    let id = Id::new_v4();
    let input = json!({
        "id": id,
        "expected": "0",
        "slug": slug(&title, id),
        "title": title,
        "markdown": page,
        "project": project,
        "purpose": "knowledge",
        "scope": "private",
        // Zack has no name for a thread, so the project is where it belongs.
        "evidence": {
            "note": format!("The thread \"{name}\" in {}{from}, {count}. A person chose them.", t3::NAME),
            "source_ref": format!("project:{project}"),
        },
    });
    client.call_op("page.save", &input, None).await?;
    Ok(format!(
        "\"{title}\" waits for you in Zack, {}. It becomes a page once you accept it there.",
        client.profile().origin
    ))
}

impl From {
    fn name(self) -> &'static str {
        match self {
            Self::Person => "You",
            Self::Agent => "Agent",
            Self::Other => "Another thread",
        }
    }
}
/// The text without what looks like a key, and how many there were.
fn safe(text: &str) -> (String, u64) {
    secrets::censor(text, "(a secret was here)")
}
/// Nothing in a message steers the terminal.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}
/// The start of a text on one line.
fn brief(text: &str, most: usize) -> String {
    let line = plain(&text.replace(['\n', '\t'], " "));
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        None => line,
        Some(_) => line.chars().take(most - 1).chain(['…']).collect(),
    }
}
/// `2 5-8` in the order of the thread. `None` if one of them is not there.
fn numbers(said: &str, most: usize) -> Option<BTreeSet<usize>> {
    let mut all = BTreeSet::new();
    for part in said.split([' ', ',']).filter(|part| !part.is_empty()) {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let (from, to): (usize, usize) = (from.parse().ok()?, to.parse().ok()?);
        if from == 0 || from > to || to > most {
            return None;
        }
        all.extend(from..=to);
    }
    (!all.is_empty()).then_some(all)
}
/// Two pages can have the same title.
fn slug(title: &str, id: Id) -> String {
    let title: String = title
        .nfkd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect();
    let words = title.split(|c: char| !c.is_ascii_alphanumeric());
    let mut slug = String::new();
    for word in words.filter(|word| !word.is_empty()) {
        if slug.len() + word.len() > 60 {
            break;
        }
        slug += &word.to_ascii_lowercase();
        slug.push('-');
    }
    slug + &id.simple().to_string()[..6]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_person_types_is_read_strictly() {
        let read = |said| numbers(said, 9).map(|all| all.into_iter().collect::<Vec<_>>());
        assert_eq!(read("5-7, 2 6"), Some(vec![2, 5, 6, 7]));
        for wrong in ["", "0", "10", "3-2", "8-10", "a", "1-", "-1", "1 x"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
        let id = Id::from_u128(0xabcdef << 104);
        assert_eq!(
            slug("Wie wir Übergaben machen!", id),
            "wie-wir-ubergaben-machen-abcdef"
        );
        assert_eq!(slug("日本", id), "abcdef");
        assert_eq!(brief("a\n\u{1b}[2Jb  c", 9), "a [2Jb c");
        assert_eq!(brief("abcdef", 4), "abc…");
    }
}
