//! What an agent sees of the services that Zack calls for it. Only what a pass opens is here, and
//! whatever is not looks like nothing at all. Setting one up is a page of the server.
use crate::access::{Viewer, db};
use crate::rights::{Pass, passes};
use crate::{Call, Tx};
use sqlx::Row;
use zack_proto::*;

/// More lines than this are no answer to a question.
const MOST: usize = 10;

/// A service somebody has a pass for.
struct Open {
    slug: String,
    name: String,
    pass: Pass,
}
async fn open(tx: &mut Tx<'_>, workspace: Id, actor: Id) -> Result<Vec<Open>, ErrorCode> {
    let mut passes = passes(tx, workspace, actor, PassKind::Service).await?;
    // Nobody gives a part of a service yet, so nothing knows what that part would be.
    passes.retain(|pass| pass.scope.is_none());
    if passes.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<Id> = passes.iter().map(|pass| pass.object).collect();
    let rows = sqlx::query(
        "SELECT id,slug,name FROM hub_servers
         WHERE workspace_id=$1 AND id=ANY($2) AND listed_at IS NOT NULL ORDER BY slug",
    )
    .bind(workspace)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let id: Id = row.get("id");
            let pass = passes.iter().find(|pass| pass.object == id)?;
            Some(Open {
                slug: row.get("slug"),
                name: row.get("name"),
                pass: pass.clone(),
            })
        })
        .collect())
}

/// The service with this short name, if this actor may at least ask for it.
pub(crate) async fn named(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    slug: &str,
) -> Result<Option<(Id, String)>, ErrorCode> {
    let mut open = open(tx, workspace, actor).await?.into_iter();
    let found = open.find(|open| open.slug == slug);
    Ok(found.map(|open| (open.pass.object, open.name)))
}

/// A tool that this actor may use now.
#[derive(Debug, Clone)]
pub struct Usable {
    pub server: Id,
    pub slug: String,
    pub name: String,
    pub about: String,
    pub input: serde_json::Value,
    pub pass: Pass,
}
/// Why somebody may not use a tool. Only [`No::Nothing`] is said to those without a pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum No {
    /// It is not there, or nobody opened it.
    Nothing,
    /// They may ask for the service with this name.
    Ask(String),
    /// A person switched it off.
    Off,
    /// It changed, and a person has to look at it first.
    Waits,
    /// It may change something, and they may only look.
    Changes,
    Code(ErrorCode),
}
impl From<ErrorCode> for No {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}
impl No {
    /// The same words in every place, with the name as it was asked for.
    pub fn told(&self, tool: &str, origin: &str) -> String {
        let service = tool.split('/').next().unwrap_or(tool);
        match self {
            Self::Nothing => nothing(origin),
            Self::Ask(name) => format!(
                "{name} is there, and you may ask for it: request.ask to an owner or admin, with open [{{\"kind\":\"service\",\"name\":\"{service}\",\"level\":\"look\"}}]."
            ),
            Self::Off => format!(
                "A person switched {tool} off. They can switch it on at {origin}/tools/{service}."
            ),
            Self::Waits => format!(
                "{service} changed {tool}, so a person has to look at it first: {origin}/tools/{service}."
            ),
            Self::Changes => {
                format!("{tool} can change something, and you may only look at {service}.")
            }
            Self::Code(code) => code.next_step().into(),
        }
    }
}
fn nothing(origin: &str) -> String {
    format!(
        "Nothing that is open to you fits. Try other words. A person connects a service or opens it to you at {origin}/tools: send them that link with request.ask."
    )
}

/// The one check before a tool is shown or called. `name` is what the caller wrote.
pub async fn usable(tx: &mut Tx<'_>, workspace: Id, actor: Id, name: &str) -> Result<Usable, No> {
    let (slug, tool) = name.split_once('/').ok_or(No::Nothing)?;
    let server = open(tx, workspace, actor)
        .await?
        .into_iter()
        .find(|open| open.slug == slug)
        .ok_or(No::Nothing)?;
    if server.pass.level < Level::Look {
        return Err(No::Ask(server.name));
    }
    let row = sqlx::query(
        "SELECT about,input,read_only,state FROM hub_tools
         WHERE workspace_id=$1 AND server_id=$2 AND name=$3 AND NOT gone",
    )
    .bind(workspace)
    .bind(server.pass.object)
    .bind(tool)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(No::Nothing)?;
    match row.get("state") {
        "on" => {}
        "waits" => return Err(No::Waits),
        _ => return Err(No::Off),
    }
    if !row.get::<bool, _>("read_only") {
        return Err(No::Changes);
    }
    Ok(Usable {
        server: server.pass.object,
        slug: server.slug,
        name: tool.into(),
        about: row.get("about"),
        input: row.get("input"),
        pass: server.pass,
    })
}

/// The words of a name or a question: `getLogs_v2` is get, logs and v2.
pub fn words(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut small = false;
    for c in text.chars() {
        if !c.is_alphanumeric() || small && c.is_uppercase() {
            words.push(String::new());
        }
        if c.is_alphanumeric() {
            words
                .last_mut()
                .expect("never empty")
                .extend(c.to_lowercase());
        }
        small = c.is_lowercase() || c.is_numeric();
    }
    words.retain(|word| !word.is_empty());
    words
}
/// The first sentence in one line.
fn sentence(about: &str) -> String {
    let plain: String = about.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = plain.find(". ").map_or(plain.len(), |at| at + 1);
    let mut short: String = plain[..end].chars().take(140).collect();
    if short.len() < end {
        short.push('…');
    }
    short
}

pub async fn tool_find(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: ToolFindInput,
) -> Result<ToolFindOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let origin = &call.core.public_origin;
    let mut out = ToolFindOutput {
        tools: vec![],
        more: None,
        tool: None,
        next_step: String::new(),
    };
    if let Some(name) = &input.name {
        match usable(tx, viewer.workspace, viewer.actor, name).await {
            Ok(tool) => {
                let mut arguments = tool.input;
                if let Some(schema) = arguments.as_object_mut() {
                    registry::slim(schema);
                }
                out.tool = Some(ToolDetail {
                    name: name.clone(),
                    about: tool.about,
                    arguments,
                    untrusted: true,
                });
                out.next_step = "zack_write op tool.call with this name and arguments.".into();
            }
            Err(No::Code(code)) => return Err(code),
            Err(no) => out.next_step = no.told(name, origin),
        }
        return Ok(out);
    }
    let mut open = open(tx, viewer.workspace, viewer.actor).await?;
    open.retain(|open| input.server.as_ref().is_none_or(|slug| *slug == open.slug));
    let mut asked = words(input.query.as_deref().unwrap_or_default());
    asked.truncate(12);
    let (look, ask): (Vec<_>, Vec<_>) =
        open.iter().partition(|open| open.pass.level >= Level::Look);
    let ids: Vec<Id> = look.iter().map(|open| open.pass.object).collect();
    // How many of the words fit decides, and then whether they stand in the name.
    let rows = sqlx::query(
        "SELECT s.slug,t.name,t.about,count(*) OVER () AS total
         FROM hub_tools t JOIN hub_servers s ON s.workspace_id=t.workspace_id AND s.id=t.server_id
         CROSS JOIN LATERAL (SELECT
             count(*) FILTER (WHERE t.words @@ to_tsquery('english',w||':*')) AS hits,
             count(*) FILTER (WHERE t.words @@ to_tsquery('english',w||':*A')) AS named
           FROM unnest($3::text[]) w) found
         WHERE t.workspace_id=$1 AND t.server_id=ANY($2) AND t.state='on' AND NOT t.gone AND t.read_only
           AND (cardinality($3::text[])=0 OR found.hits>0)
         ORDER BY found.hits DESC,found.named DESC,s.slug,t.name LIMIT $4",
    )
    .bind(viewer.workspace)
    .bind(ids)
    .bind(&asked)
    .bind(MOST as i64)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for row in &rows {
        let (slug, name): (&str, &str) = (row.get("slug"), row.get("name"));
        let about = sentence(row.get("about"));
        out.tools.push(format!("{slug}/{name}  {about}  look"));
    }
    let total = rows.first().map_or(0, |row| row.get::<i64, _>("total"));
    let more = u32::try_from(total).unwrap_or(u32::MAX) - rows.len() as u32;
    out.more = (more > 0).then_some(more);
    out.next_step = if !rows.is_empty() {
        "tool.find with name shows the arguments, zack_write op tool.call runs it.".into()
    } else if ask.is_empty() {
        nothing(origin)
    } else {
        let told = ask.iter().take(3);
        let told = told.map(|open| No::Ask(open.name.clone()).told(&open.slug, origin));
        told.collect::<Vec<_>>().join(" ")
    };
    Ok(out)
}

/// One line for `prime`, or nothing.
pub(crate) async fn line(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Option<String>, ErrorCode> {
    const NAMES: usize = 6;
    let open = open(tx, viewer.workspace, viewer.actor).await?;
    let mut names: Vec<_> = open
        .into_iter()
        .filter(|open| open.pass.level >= Level::Look)
        .map(|open| open.slug)
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    if names.len() > NAMES {
        names.truncate(NAMES);
        names.push("…".into());
    }
    Ok(Some(format!("Services: {} (tool.find)", names.join(", "))))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_fall_into_words() {
        assert_eq!(words("getLogs_v2"), ["get", "logs", "v2"]);
        assert_eq!(words("list-HTTP logs?"), ["list", "http", "logs"]);
        assert_eq!(words(" & :* | "), [""; 0]);
    }
    #[test]
    fn a_line_holds_one_sentence() {
        assert_eq!(sentence("Reads logs. Then\nmore."), "Reads logs.");
        assert_eq!(sentence("Reads\n logs of v1.2"), "Reads logs of v1.2");
        assert_eq!(sentence(&"ü".repeat(200)), "ü".repeat(140) + "…");
        assert_eq!(sentence(&"ü".repeat(140)), "ü".repeat(140));
    }
}
