//! The side of whoever got a link. One address: a page for a person, plain text for a program. It
//! shows one room and nothing else, and every address that opens none gives the same answer.
use super::plain::{self, gone_plain, say, sent, trouble_plain};
use super::*;

/// Reads of one address per ten minutes. An open page asks about 25 times.
const READS: u32 = 900;
/// Messages over one link per ten minutes.
const SENDS: u32 = 40;

const WIDE: &str = " class=\"wide\"";
#[derive(Deserialize, Default)]
#[serde(default)]
struct Ask {
    /// Only what came after this message, and wait for it if there is none.
    after: Option<i32>,
    /// The same for our own script, which wants the number alone.
    news: Option<i32>,
}
/// Whether this is a browser that shows pages. Programs that read the web name a plain text first.
fn page_wanted(parts: &Parts) -> bool {
    let accept = text(&parts.headers, "accept").unwrap_or_default();
    let at = |kind| accept.find(kind).unwrap_or(usize::MAX);
    at("text/html") < at("text/markdown").min(at("text/plain"))
}
/// The one answer to every address that opens nothing. Whoever sends a text to one gets it back.
fn gone(parts: &Parts, typed: &str) -> Response {
    if !page_wanted(parts) {
        return gone_plain();
    }
    let title = t!("rooms.link_dead");
    let body = format!(
        "<article class=\"card\"><h1>{title}</h1><p>{}</p>{}</article>",
        t!("rooms.link_dead_why"),
        if typed.trim().is_empty() {
            String::new()
        } else {
            format!(
                "<label class=\"f\">{}<textarea class=\"t\" rows=\"8\" readonly>\n{}</textarea></label>",
                t!("rooms.unsent"),
                tagless(typed)
            )
        }
    );
    sized(PAGE_LIMIT + 6 * typed.len(), 404, title, WIDE, "", &body)
}
fn trouble(parts: &Parts, code: ErrorCode) -> Response {
    match code {
        ErrorCode::NotFound | ErrorCode::Expired => gone(parts, ""),
        _ if page_wanted(parts) => failed(code),
        _ => trouble_plain(code),
    }
}
/// The room this address opens. `NotFound` for everything else.
async fn entered(app: &App, parts: &Parts, token: &str) -> Result<(Id, Room, Grant), ErrorCode> {
    auth::throttle(app, parts, "ask", READS)?;
    let workspace = app.home().await?.ok_or(ErrorCode::NotFound)?;
    let link = opened(app, workspace, token).ok_or(ErrorCode::NotFound)?;
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let (room, grant) = rooms::enter(&mut tx, workspace, link)
        .await?
        .ok_or(ErrorCode::NotFound)?;
    Ok((workspace, room, grant))
}
/// Only shows. Chat previews and mail scanners open every link they see.
pub(super) async fn show(
    State(app): AppRef,
    Path(token): Path<String>,
    request: Request,
) -> Response {
    let (parts, _) = request.into_parts();
    let ask = Query::<Ask>::try_from_uri(&parts.uri).map_or_else(|_| Ask::default(), |q| q.0);
    let run = async {
        let (workspace, mut room, grant) = entered(&app, &parts, &token).await?;
        let reader = Reader::Link(workspace, grant.id);
        if let Some(seen) = ask.news {
            let now = news(&app, seen, reader).await?;
            return Ok(say(200, now.to_string()));
        }
        // A helper is a program, whatever it says it accepts.
        if grant.role.outside() && page_wanted(&parts) && ask.after.is_none() {
            return page(&app, &parts, workspace, &room, &grant, 200, None, "").await;
        }
        if let Some(seen) = ask.after {
            room.last = news(&app, seen, reader).await?;
        }
        plain::show(&app, workspace, &room, &grant, ask.after).await
    };
    run.await.unwrap_or_else(|code| trouble(&parts, code))
}

// For a person

#[expect(clippy::too_many_arguments)]
async fn page(
    app: &App,
    parts: &Parts,
    workspace: Id,
    room: &Room,
    grant: &Grant,
    status: u16,
    message: Option<&str>,
    typed: &str,
) -> Result<Response, ErrorCode> {
    let pre = pre_cookie(app, parts).map_or_else(|| b64(&random::<16>()), str::to_owned);
    let path = parts.uri.path();
    let address = address(app, workspace, grant.id);
    let mut tx = app.scoped(workspace, Id::nil()).await?;
    let said = rooms::messages(&mut tx, workspace, room.id, 0).await?;
    let mut main = format!(
        "<article class=\"card\">{}<div class=\"top\"><b>{}</b><span>{}</span></div><h1>{}</h1>",
        note(message),
        cut(&room.host_name, 80),
        cut(&room.company, 80),
        cut(&room.title, 180)
    );
    main += &shown(
        &mut tx,
        workspace,
        room,
        &format!("{path}/files/"),
        t!("rooms.files"),
    )
    .await?;
    drop(tx);
    let _ = write!(
        main,
        "<p class=\"fine\">{} {}</p></article>",
        t!("rooms.guest_note", company = cut(&room.company, 80)),
        t!("rooms.open_until_guest", when = moment(room.until))
    );
    // The script puts new messages in here, and leaves what somebody types alone.
    main += "<div data-live=\"said\">";
    if !said.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}</h2>",
            t!("rooms.so_far")
        );
        main += &talk(&said, |one| {
            let mine = one.link == Some(grant.id);
            let who = if mine {
                t!("rooms.you").into()
            } else {
                cut(&one.who, 80)
            };
            let by = if one.program {
                format!(", {}", t!("rooms.by_ai"))
            } else {
                String::new()
            };
            (
                format!("<b>{who}</b>{by} · {}", moment(one.at)),
                String::new(),
            )
        });
        main += "</section>";
    }
    main += "</div>";
    let _ = write!(
        main,
        "<section class=\"card\" data-last=\"{}\"><form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"challenge\" value=\"{}\"><label class=\"f\">{}<textarea class=\"t\" name=\"text\" rows=\"5\" data-unsent=\"{}\" required maxlength=\"{}\">\n{}</textarea></label><button class=\"p\" name=\"action\" value=\"say\">{}</button></form></section>",
        room.last,
        csrf(app, &pre, path),
        Id::new_v4(),
        if grant.role == Role::Guest && said.is_empty() {
            t!("rooms.your_answer")
        } else {
            t!("rooms.your_message")
        },
        t!("rooms.unsent"),
        rooms::TEXT,
        tagless(typed),
        t!("rooms.send_to", name = cut(&room.host_name, 80))
    );
    let line = t!("rooms.guest_line", address = address);
    let mut paste = format!(
        "{}\n\n{}\n\n{}",
        t!("rooms.guest_paste"),
        room.title,
        room.body
    );
    for one in &said {
        let _ = write!(paste, "\n\n{}: {}", one.who, one.text);
    }
    let copy = |text: &str| {
        format!(
            "<pre class=\"line\" data-copy=\"{}\" data-done=\"{}\">{text}</pre>",
            t!("rooms.copy"),
            t!("rooms.copied")
        )
    };
    let _ = write!(
        main,
        "<section class=\"card\"><details><summary>{}</summary><h3>{}</h3><p>{}</p><div data-live=\"paste\">{}</div><h3>{}</h3><p>{}</p>{}</details></section>",
        t!("rooms.let_ai"),
        t!("rooms.chat_in_browser"),
        t!("rooms.chat_how"),
        copy(&esc(&paste)),
        t!("rooms.agent_on_computer"),
        t!("rooms.agent_how"),
        copy(&esc(&line))
    );
    let title = match grant.role {
        // The title of a tab is what a chat shows as the preview of a link.
        Role::Guest => t!("rooms.tab_question"),
        _ => t!("rooms.tab_project"),
    };
    let mut reply = live(status, title, WIDE, typed, &main);
    let cookie = auth::set_cookie(app, &auth::cookie_name(app, PRE_COOKIE), &pre, 3600);
    reply.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(reply)
}

// Answering

/// A browser says where a form comes from. A program does not.
fn from_page(parts: &Parts) -> bool {
    parts.headers.contains_key(header::ORIGIN) || parts.headers.contains_key("sec-fetch-site")
}
/// The text of a program. `curl -d` calls everything a form, so one without our fields is the text.
fn received(parts: &Parts, body: &[u8]) -> Result<String, ErrorCode> {
    let text = std::str::from_utf8(body).map_err(|_| ErrorCode::InvalidInput)?;
    if crate::is_json(&parts.headers) {
        let value: Value = serde_json::from_str(text).map_err(|_| ErrorCode::InvalidInput)?;
        let said = value.as_str().or_else(|| value["text"].as_str());
        return said.map(str::to_owned).ok_or(ErrorCode::InvalidInput);
    }
    Ok(text.into())
}
/// `once` names the form of a page. A program has none.
async fn send(
    app: &App,
    workspace: Id,
    link: Id,
    text: &str,
    once: Option<Id>,
) -> Result<i32, ErrorCode> {
    let limit = Duration::from_secs(600);
    app.limiter.hit(format!("ask/{link}"), SENDS, limit)?;
    let place = format!("{}{PATH}/", app.core.public_origin);
    app.core
        .room_say(
            workspace,
            By::Link(link),
            text,
            once,
            once.is_none(),
            &place,
        )
        .await
}
pub(super) async fn answer(
    State(app): AppRef,
    Path(token): Path<String>,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let request = Request::from_parts(parts.clone(), body);
    let run = async {
        let (workspace, room, grant) = match entered(&app, &parts, &token).await {
            Err(ErrorCode::NotFound) if from_page(&parts) => {
                let (parts, form) = submitted(&app, request).await?;
                return Ok(gone(&parts, &form.text));
            }
            other => other?,
        };
        if !from_page(&parts) {
            let (parts, body) = crate::read(request).await.map_err(|p| p.0.code)?;
            let n = send(&app, workspace, grant.id, &received(&parts, &body)?, None).await?;
            return Ok(sent(&address(&app, workspace, grant.id), n));
        }
        if !grant.role.outside() {
            return Err(ErrorCode::NotFound);
        }
        let path = parts.uri.path().to_owned();
        let (parts, form) = submitted(&app, request).await?;
        let typed = form.text.replace("\r\n", "\n");
        let again = |status, message: &'static str| {
            page(
                &app,
                &parts,
                workspace,
                &room,
                &grant,
                status,
                Some(message),
                &typed,
            )
        };
        if !pre_cookie(&app, &parts).is_some_and(|pre| csrf_valid(&app, pre, &path, &form.csrf)) {
            let message = t!("rooms.old");
            return again(403, message).await;
        }
        let once = Some(form.challenge.ok_or(ErrorCode::InvalidInput)?);
        match send(&app, workspace, grant.id, &typed, once).await {
            Ok(_) => Ok(redirect(&path)),
            Err(ErrorCode::InvalidInput) => again(400, t!("rooms.write_first")).await,
            Err(ErrorCode::TooLarge) => {
                let message = t!("rooms.guest_too_long");
                again(413, message).await
            }
            Err(ErrorCode::InvalidTransition) => {
                let message = t!("rooms.guest_full");
                again(409, message).await
            }
            Err(ErrorCode::RateLimited) => {
                let message = t!("rooms.guest_many");
                again(429, message).await
            }
            // It ended a moment ago.
            Err(ErrorCode::NotFound) => Ok(gone(&parts, &typed)),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(|code| trouble(&parts, code))
}
/// A copy of a file. It is saved and never shown, whatever is in it.
pub(super) async fn file(
    State(app): AppRef,
    Path((token, id)): Path<(String, String)>,
    request: Request,
) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let (workspace, room, _) = entered(&app, &parts, &token).await?;
        let id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        let mut tx = app.scoped(workspace, Id::nil()).await?;
        let (name, bytes) = rooms::file(&mut tx, workspace, room.id, id).await?;
        drop(tx);
        let words = !bytes.contains(&0) && std::str::from_utf8(&bytes).is_ok();
        let kind = if words {
            "text/plain; charset=utf-8"
        } else {
            "application/octet-stream"
        };
        let name: String = name
            .bytes()
            .map(|b| match b {
                b if b.is_ascii_alphanumeric() || b"-_.".contains(&b) => char::from(b).to_string(),
                b => format!("%{b:02X}"),
            })
            .collect();
        Response::builder()
            .header(header::CONTENT_TYPE, kind)
            .header(header::CACHE_CONTROL, "no-store")
            .header(
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox",
            )
            .header("x-robots-tag", "noindex, nofollow")
            .header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename*=UTF-8''{name}"),
            )
            .body(bytes.into())
            .map_err(|_| ErrorCode::Unavailable)
    };
    run.await.unwrap_or_else(|code| trouble(&parts, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_gets_text_and_a_browser_the_page() {
        let wants = |accept: Option<&str>| {
            let mut request = Request::get("/ask/x");
            if let Some(accept) = accept {
                request = request.header("accept", accept);
            }
            page_wanted(
                &request
                    .body(axum::body::Body::empty())
                    .unwrap()
                    .into_parts()
                    .0,
            )
        };
        assert!(wants(Some("text/html,application/xhtml+xml,*/*;q=0.8")));
        for program in [
            None,
            Some("*/*"),
            Some("text/markdown, text/html, */*"),
            Some("text/plain"),
        ] {
            assert!(!wants(program), "{program:?}");
        }
    }
    #[test]
    fn a_program_may_send_in_every_common_way() {
        let read = |kind: &str, body: &str| {
            let request = Request::post("/ask/x").header("content-type", kind);
            received(
                &request
                    .body(axum::body::Body::empty())
                    .unwrap()
                    .into_parts()
                    .0,
                body.as_bytes(),
            )
        };
        assert_eq!(read("text/plain", "a & b").unwrap(), "a & b");
        assert_eq!(
            read("application/x-www-form-urlencoded", "50% = half").unwrap(),
            "50% = half"
        );
        assert_eq!(
            read("application/json", r#"{"text":"yes"}"#).unwrap(),
            "yes"
        );
        assert_eq!(read("application/json", "\"yes\"").unwrap(), "yes");
        assert!(read("application/json", "{}").is_err());
    }
}
