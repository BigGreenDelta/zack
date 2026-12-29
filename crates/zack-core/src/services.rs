//! What an agent sees of the services that Zack calls for it. Only what a pass opens is here, and
//! whatever is not looks like nothing at all. Setting one up is a page of the server.
use crate::access::{Viewer, Why, because, db};
use crate::requests::ALLOWED;
use crate::rights::{ACT, Pass, allows, pass, passes};
use crate::{Call, Principal, Tx};
use sqlx::Row;
use zack_proto::*;

/// More lines than this are no answer to a question.
const MOST: usize = 10;

/// A service somebody has a pass for.
struct Open {
    slug: String,
    name: String,
    /// Everybody has a sign-in of their own there.
    each: bool,
    pass: Pass,
}
/// How a service is called where a person decides about it.
pub fn whose(name: &str, each: bool) -> String {
    match each {
        true => format!("the {name} of their own person"),
        false => name.into(),
    }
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
        "SELECT id,slug,name,account='each' AS each FROM hub_servers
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
                each: row.get("each"),
                pass: pass.clone(),
            })
        })
        .collect())
}

/// The service with this short name, if this actor may at least ask for it. The last one is whether
/// anything there can be changed.
pub(crate) async fn named(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    slug: &str,
) -> Result<Option<(Id, String, bool)>, ErrorCode> {
    let mut open = open(tx, workspace, actor).await?.into_iter();
    let Some(found) = open.find(|open| open.slug == slug) else {
        return Ok(None);
    };
    let changes: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM hub_tools WHERE workspace_id=$1 AND server_id=$2 AND NOT read_only AND NOT gone)",
    )
    .bind(workspace)
    .bind(found.pass.object)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let name = whose(&found.name, found.each);
    Ok(Some((found.pass.object, name, changes)))
}

/// A tool that this actor may use now.
#[derive(Debug, Clone)]
pub struct Usable {
    pub server: Id,
    pub slug: String,
    pub name: String,
    pub name_of_service: String,
    pub about: String,
    pub input: serde_json::Value,
    pub pass: Pass,
    /// A person decides about every call: it may delete something, or it changes something and the
    /// person of this agent wants to approve that.
    pub asks: bool,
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
    /// A person decides about each call, and nobody allowed this one.
    Asks,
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
                format!(
                    "{tool} can change something, and you may only look at {service}. If you need more: request.ask to an owner or admin, with open [{{\"kind\":\"service\",\"name\":\"{service}\",\"level\":\"work\"}}]."
                )
            }
            Self::Asks => format!(
                "A person decides about each call of {tool}. Send request.ask to your person with call {{\"name\":\"{tool}\",\"arguments\":{{…}}}}. After a yes, repeat tool.call with the same arguments and approved, the id of that request."
            ),
            Self::Code(code) => code.next_step().into(),
        }
    }
}
fn nothing(origin: &str) -> String {
    format!(
        "Nothing that is open to you fits. Try other words. A person connects a service or opens it to you at {origin}/tools: send them that link with request.ask."
    )
}

/// Whether the person of this agent wants to approve what it changes.
async fn approves(tx: &mut Tx<'_>, workspace: Id, actor: Id) -> Result<bool, ErrorCode> {
    let row: Option<(bool, serde_json::Value)> =
        sqlx::query_as("SELECT kind='human',policy FROM actors WHERE workspace_id=$1 AND id=$2")
            .bind(workspace)
            .bind(actor)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let (human, policy) = row.ok_or(ErrorCode::NotFound)?;
    Ok(!human && !allows(&policy, ACT))
}

/// The one check before a tool is shown or called, or its answer is read again. `name` is what the caller wrote.
pub async fn usable(tx: &mut Tx<'_>, workspace: Id, actor: Id, name: &str) -> Result<Usable, No> {
    // A call does not go through `Core::dispatch`, which asks this for everything else.
    crate::parts::check(tx, workspace, "tool.call").await?;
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
        "SELECT about,input,read_only,destructive,state FROM hub_tools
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
    let changes = !row.get::<bool, _>("read_only");
    if changes && server.pass.level < Level::Work {
        return Err(No::Changes);
    }
    Ok(Usable {
        server: server.pass.object,
        slug: server.slug,
        name: tool.into(),
        name_of_service: server.name,
        about: row.get("about"),
        input: row.get("input"),
        pass: server.pass,
        asks: row.get("destructive") || changes && approves(tx, workspace, actor).await?,
    })
}

/// How long a yes to a call counts.
const YES: chrono::TimeDelta = chrono::TimeDelta::hours(1);
/// Whether this person decides about calls of `actor` to a service: an owner or admin, or the person of an
/// agent who may change things there themself.
async fn decides(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    actor: Id,
    server: Id,
) -> Result<bool, ErrorCode> {
    let row: Option<(bool, bool)> = sqlx::query_as(
        "SELECT p.role IN ('owner','admin'),EXISTS(SELECT FROM actors a WHERE a.workspace_id=$1
           AND a.id=$3 AND coalesce(a.owner_id,a.id)=p.id)
         FROM actors p WHERE p.workspace_id=$1 AND p.id=$2 AND p.kind='human' AND p.enabled
           AND p.archived_at IS NULL",
    )
    .bind(workspace)
    .bind(person)
    .bind(actor)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let service = PassObject {
        kind: PassKind::Service,
        id: server,
    };
    Ok(match row {
        Some((true, _)) => true,
        Some((_, true)) => match pass(tx, workspace, person, service, Level::Work).await {
            Ok(_) => true,
            Err(ErrorCode::NotFound | ErrorCode::Forbidden) => false,
            Err(code) => return Err(code),
        },
        _ => false,
    })
}
/// A call for the card of a person. Only one that has to be asked for gets there.
pub(crate) async fn asked(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    to: Id,
    call: Called,
) -> Result<Calls, ErrorCode> {
    let tool = usable(tx, viewer.workspace, viewer.actor, &call.name).await;
    let tool = tool.map_err(|no| match no {
        No::Code(code) => code,
        No::Nothing => ErrorCode::NotFound,
        _ => ErrorCode::Forbidden,
    })?;
    if !tool.asks {
        return Err(ErrorCode::InvalidInput);
    }
    if !decides(tx, viewer.workspace, to, viewer.actor, tool.server).await? {
        because(Why::Giver);
        return Err(ErrorCode::Forbidden);
    }
    Ok(Calls {
        name: call.name,
        arguments: call.arguments,
        service: tool.name_of_service,
        about: sentence(&tool.about),
    })
}
/// The person said yes. Both may have lost their access since the question.
pub(crate) async fn allowed(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    requester: Id,
    call: &Calls,
) -> Result<(), ErrorCode> {
    let tool = usable(tx, viewer.workspace, requester, &call.name).await;
    let tool = tool.map_err(|no| match no {
        No::Code(code) => code,
        _ => ErrorCode::NotFound,
    })?;
    let fine = decides(tx, viewer.workspace, viewer.actor, requester, tool.server).await?;
    fine.then_some(()).ok_or(ErrorCode::Forbidden)
}
/// Whether a person allowed exactly this call on that card. How often it was made is not asked here.
pub async fn approved(
    tx: &mut Tx<'_>,
    p: Principal,
    request: Id,
    name: &str,
    arguments: &serde_json::Map<String, serde_json::Value>,
) -> Result<bool, ErrorCode> {
    let row: Option<(serde_json::Value, bool)> = sqlx::query_as(
        "SELECT body,EXISTS(SELECT FROM actors a WHERE a.workspace_id=$1 AND a.id=r.target_id
           AND a.enabled AND a.archived_at IS NULL)
         FROM requests r WHERE workspace_id=$1 AND id=$2 AND kind='ask' AND state='answered'
           AND requester_id=$3 AND requester_connection_id=$4",
    )
    .bind(p.workspace)
    .bind(request)
    .bind(p.actor)
    .bind(p.connection)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some((body, true)) = row else {
        return Ok(false);
    };
    let said: Option<Time> = serde_json::from_value(body[ALLOWED].clone()).ok();
    let call = &body["call"];
    Ok(said.is_some_and(|at| at + YES > chrono::Utc::now())
        && call["name"] == name
        && call["arguments"].as_object() == Some(arguments))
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
        untrusted: false,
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
                out.next_step = match tool.asks {
                    true => No::Asks.told(name, origin),
                    false => "zack_write op tool.call with this name and arguments.".into(),
                };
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
    let works = |open: &&Open| open.pass.level >= Level::Work;
    let change: Vec<Id> = look
        .iter()
        .copied()
        .filter(works)
        .map(|open| open.pass.object)
        .collect();
    // How many of the words fit decides, and then whether they stand in the name.
    let rows = sqlx::query(
        "SELECT s.slug,t.name,t.about,t.read_only,t.destructive,count(*) OVER () AS total
         FROM hub_tools t JOIN hub_servers s ON s.workspace_id=t.workspace_id AND s.id=t.server_id
         CROSS JOIN LATERAL (SELECT
             count(*) FILTER (WHERE t.words @@ to_tsquery('english',w||':*')) AS hits,
             count(*) FILTER (WHERE t.words @@ to_tsquery('english',w||':*A')) AS named
           FROM unnest($3::text[]) w) found
         WHERE t.workspace_id=$1 AND t.server_id=ANY($2) AND t.state='on' AND NOT t.gone AND (t.read_only OR t.server_id=ANY($5))
           AND (cardinality($3::text[])=0 OR found.hits>0)
         ORDER BY found.hits DESC,found.named DESC,s.slug,t.name LIMIT $4",
    )
    .bind(viewer.workspace)
    .bind(ids)
    .bind(&asked)
    .bind(MOST as i64)
    .bind(change)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let approves = !viewer.allowed(ACT);
    out.untrusted = !rows.is_empty();
    for row in &rows {
        let (slug, name): (&str, &str) = (row.get("slug"), row.get("name"));
        let about = sentence(row.get("about"));
        let kind = match (row.get("read_only"), row.get("destructive")) {
            (true, _) => "look",
            (_, false) if !approves => "changes",
            _ => "asks first",
        };
        out.tools.push(format!("{slug}/{name}  {about}  {kind}"));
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
