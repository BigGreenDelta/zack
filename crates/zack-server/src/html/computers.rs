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
        intro: Words(|| "<h1>Sign in to see your computers</h1>".into()),
        front: false,
        kept: String::new(),
    }
}
/// What is true now, and what was only asked for.
fn state(computer: &Computer) -> &'static str {
    match (computer.stop, computer.removed) {
        (Stop::Asked, false) => "Asked to close. It has not looked since.",
        (Stop::Asked, true) => "Removed. It has not looked since.",
        _ if computer.closed => "Closed. Only somebody at this computer can open it again.",
        _ if computer.online => "On",
        _ => "Off",
    }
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
        "<h2>{}</h2><ul class=\"rows\">{}</ul>",
        t!("screens.history"),
        list.html
    )
}
fn row(token: &str, computer: &Computer) -> String {
    let name = esc(&computer.name);
    let admin = if computer.root {
        " · as administrator"
    } else {
        ""
    };
    let button = |action: &str, class: &str, text: &str| {
        format!(
            "<form class=\"bar\" method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"computer\" value=\"{}\"><button name=\"action\" value=\"{action}\"{class}>{text}</button></form>",
            computer.id
        )
    };
    let agents = match (computer.agents_allowed, computer.agents_asked) {
        _ if computer.removed => "",
        (false, _) => "No agents",
        (true, 0) => "Agents may work there",
        (true, _) => "Agents were asked to stop. It has not looked since.",
    };
    let mut row = format!(
        "<li><p><b>{name}</b><small>{}{admin}</small><small>{}</small><small>{agents}</small></p>",
        esc(&computer.system),
        state(computer)
    );
    if !computer.removed {
        if let Some(turn) = &computer.screen.turn {
            row += &screen(token, computer, turn);
        }
        if computer.agents_allowed && computer.agents_asked == 0 {
            row += &button("agents", "", "No agents");
        }
        if !computer.closed && computer.stop != Stop::Asked {
            row += &button("close", "", "Close");
        }
        let _ = write!(
            row,
            "<details><summary>Remove…</summary><p>{name} is signed out and no longer reaches your others. To have it back, add it again.</p>{}</details>",
            button("remove", "", "Remove")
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
    let list = match none {
        true => "<p>None yet. In a terminal on a computer that is signed in, run <code>zack computer add</code>. From then on your computers reach each other with <code>ssh</code>, through this server.</p>".into(),
        false => format!(
            "<ul class=\"rows\">{}</ul>{}<p class=\"fine\">Everything between them goes through this server, which cannot read it. To add one, run <code>zack computer add</code> in a terminal on one of them. To let your agents work on one, run <code>zack computer agents on</code> there.</p>",
            list.html,
            if list.full { "<p>There are more. <code>zack computer list</code> shows all.</p>" } else { "" }
        ),
    };
    let history = match log.is_empty() {
        true => String::new(),
        false => history(&log),
    };
    let main = format!(
        "<div class=\"bar\"><p><a href=\"/\">← Back to home</a></p></div><section class=\"card\"><h1>Computers</h1>{list}{history}</section>"
    );
    Ok(layout(200, "Computers", " class=\"wide\"", &main))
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
