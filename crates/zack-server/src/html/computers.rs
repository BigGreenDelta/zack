//! The computers of a person that reach each other, for a phone or any browser. This page can only take
//! away: one is added and opened at the computers themselves. See docs/ROAD.md.
use super::*;
use crate::road;
use zack_proto::{
    road::{Computer, Stop},
    screen::{Did, Ended, Turn, TurnState, What},
};

const PATH: &str = "/computers";

fn sign_in(parts: &Parts) -> SignIn<'_> {
    SignIn {
        path: parts.uri.path_and_query().map_or(PATH, |p| p.as_str()),
        intro: Words(|| format!("<h1>{}</h1>", t!("road.sign_in"))),
        front: false,
        kept: String::new(),
    }
}
/// What is true now, and what was only asked for.
fn state(computer: &Computer) -> &'static str {
    match (computer.stop, computer.removed) {
        (Stop::Asked, false) => t!("road.asked_to_close"),
        (Stop::Asked, true) => t!("road.removed"),
        _ if computer.closed => t!("road.closed_long"),
        _ if computer.online => t!("road.on"),
        _ => t!("road.off"),
    }
}
/// Whether [`state`] is one word.
fn plain(computer: &Computer) -> bool {
    computer.stop != Stop::Asked && !computer.closed
}
/// What an agent wants or does at the screen there. A yes is said at the computers themselves.
fn screen(token: &str, computer: &Computer, turn: &Turn) -> String {
    let (what, button) = match turn.state {
        TurnState::Asks => (t!("screens.web_asks"), t!("screens.no")),
        TurnState::Looks => (t!("screens.web_looks"), t!("screens.stop")),
        TurnState::Acts => (t!("screens.web_acts"), t!("screens.stop")),
    };
    let time = turn.until.format("%Y-%m-%dT%H:%M:%SZ");
    let who = t!(
        "screens.web_on",
        agent = esc(&turn.agent),
        from = esc(&turn.from)
    );
    let words = format!(
        "<p><b>{who}</b><small>{what} <time datetime=\"{time}\">{}</time></small><small>{}</small></p>",
        turn.until.format("%H:%M UTC"),
        esc(&turn.job)
    );
    let end = match turn.stopping {
        true => format!("<small>{}</small>", t!("screens.web_stop_requested")),
        false => format!(
            "<form class=\"bar\" method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"computer\" value=\"{}\"><input type=\"hidden\" name=\"turn\" value=\"{}\"><button name=\"action\" value=\"stop\">{button}</button></form>",
            computer.id, turn.id
        ),
    };
    words + &end
}
/// What agents wanted and did at the screens, for the person whose computers these are.
fn history(all: &[(String, Did)]) -> String {
    let mut list = Bounded::new(24_000);
    for (to, did) in all.iter().take(50) {
        let (agent, from, to) = (esc(&did.agent), esc(&did.from), esc(to));
        let what = match did.what {
            What::Now(TurnState::Asks) => t!("screens.did_ask"),
            What::Now(TurnState::Looks) => t!("screens.did_look"),
            What::Now(TurnState::Acts) => t!("screens.did_act"),
            What::Ended(Ended::Refused) => t!("screens.did_refused"),
            What::Ended(Ended::Unanswered) => t!("screens.did_unanswered"),
            What::Ended(Ended::Stopped) => t!("screens.did_stopped"),
            What::Ended(Ended::Escape) => t!("screens.did_escape"),
            What::Ended(Ended::Off) => t!("screens.did_off"),
            What::Ended(Ended::Time) => t!("screens.did_time"),
            What::Ended(Ended::Left) => t!("screens.did_left"),
            What::Ended(Ended::Unheard) => t!("screens.did_unheard"),
        };
        list.push(&format!(
            "<li><p><b>{}</b><small>{what} · <time datetime=\"{}\">{}</time></small></p></li>",
            t!("screens.did_who", agent = agent, from = from, to = to),
            did.at.format("%Y-%m-%dT%H:%M:%SZ"),
            did.at.format("%Y-%m-%d %H:%M UTC"),
        ));
    }
    format!(
        "<details><summary>{}</summary><ul class=\"rows\">{}</ul></details>",
        t!("screens.history"),
        list.html
    )
}
fn row(token: &str, computer: &Computer) -> String {
    let name = esc(&computer.name);
    let system = esc(&computer.system);
    let system = match computer.root {
        true => t!("road.as_administrator", system = system),
        false => system,
    };
    let button = |action: &str, class: &str, text: &str| {
        format!(
            "<form class=\"bar\" method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"computer\" value=\"{}\"><button name=\"action\" value=\"{action}\"{class}>{text}</button></form>",
            computer.id
        )
    };
    let agents = match (computer.agents_allowed, computer.agents_asked) {
        _ if computer.removed => "",
        (false, _) => t!("road.no_agents"),
        (true, 0) => t!("road.agents_may"),
        (true, _) => t!("road.agents_asked"),
    };
    // What is short stands in one line, a sentence has its own.
    let facts = [
        (&*system, true),
        (state(computer), plain(computer)),
        (agents, computer.agents_asked == 0),
    ];
    let of = |short: bool| {
        let all = facts
            .iter()
            .filter(move |f| f.1 == short && !f.0.is_empty());
        all.map(|f| f.0)
    };
    let short: Vec<&str> = of(true).collect();
    let long: String = of(false).map(|f| format!("<small>{f}</small>")).collect();
    let mut row = format!(
        "<li><p><b>{}{name}</b><small>{}</small>{long}</p>",
        mark::known(&computer.system),
        short.join(" · ")
    );
    if !computer.removed {
        if let Some(turn) = &computer.screen.turn {
            row += &screen(token, computer, turn);
        }
        let agents = computer.agents_allowed && computer.agents_asked == 0;
        let close = !computer.closed && computer.stop != Stop::Asked;
        let mut acts = String::new();
        if agents {
            acts += &button("agents", "", t!("road.no_agents"));
        }
        if close {
            acts += &button("close", "", t!("road.close"));
        }
        if !acts.is_empty() {
            let _ = write!(row, "<div class=\"acts\">{acts}</div>");
        }
        let _ = write!(
            row,
            "<details><summary>{}</summary><p>{}</p>{}</details>",
            t!("road.remove_more"),
            t!("road.gone_text", name = name),
            button("remove", "", t!("road.remove"))
        );
    }
    row + "</li>"
}

pub(super) async fn show(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, _) = request.into_parts();
        match person(&app, &parts).await? {
            Some(caller) => page(&app, &caller).await,
            None => Ok(sign_in(&parts).show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn page(app: &App, caller: &Caller) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let asker = road::Asker::of(&mut tx, p, true).await?;
    let all = road::computers(app, &mut tx, &asker).await?.computers;
    let log = asker.log(&mut tx).await?;
    drop(tx);
    let token = csrf(app, &holder(caller), PATH);
    // One that is gone and knows it is of no interest any more.
    let shown = all.iter().filter(|c| !c.removed || c.stop == Stop::Asked);
    let mut list = Bounded::new(24_000);
    let mut none = true;
    for computer in shown {
        none = false;
        list.push(&row(&token, computer));
    }
    let code = |text: &str| format!("<code>{text}</code>");
    let add = code("zack computer add");
    let list = match none {
        true => format!(
            "<p>{}</p>",
            t!("road.none_web", command = add, ssh = code("ssh"))
        ),
        false => {
            let more = t!("road.more", command = code("zack computer list"));
            let more = format!("<p>{more}</p>");
            let agents = code("zack computer agents on");
            format!(
                "<ul class=\"rows\">{}</ul>{}<p class=\"fine\">{} {}</p>",
                list.html,
                if list.full { &*more } else { "" },
                t!("road.shares_end"),
                t!("road.note_web", add = add, agents = agents)
            )
        }
    };
    let history = match log.is_empty() {
        true => String::new(),
        false => history(&log),
    };
    let main = format!(
        "<div class=\"bar\"><p><a href=\"/access\">{}</a></p></div><section class=\"card\"><h1>{}</h1>{list}{history}</section>",
        t!("tools.back_to_access"),
        t!("road.computers"),
    );
    Ok(layout(200, t!("road.computers"), " class=\"wide\"", &main))
}

pub(super) async fn save(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&parts).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let id = form.computer.ok_or(ErrorCode::InvalidInput)?;
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let asker = road::Asker::of(&mut tx, p, true).await?;
        drop(tx);
        match form.action.as_str() {
            "close" => road::ask_to_close(&app, &asker, id).await?,
            "stop" => {
                let turn = form.turn.ok_or(ErrorCode::InvalidInput)?;
                match road::end_turn(&app, &asker, id, turn).await {
                    // It is over already.
                    Err(ErrorCode::NotFound) => {}
                    done => done?,
                }
            }
            "agents" => road::ask_agents_out(&app, &asker, id).await?,
            "remove" => road::take_out(&app, &asker, id).await?,
            _ => return Err(ErrorCode::InvalidInput),
        }
        Ok(redirect(PATH))
    };
    run.await.unwrap_or_else(failed)
}
