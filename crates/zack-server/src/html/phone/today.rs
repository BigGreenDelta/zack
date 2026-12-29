use super::*;
use zack_proto::{IssueTodayInput, IssueTodayOutput};

pub(super) async fn sign_in(State(app): AppRef, request: Request) -> Response {
    enter(&app, TODAY, request).await
}

#[derive(Deserialize)]
pub(super) struct Page {
    cursor: Option<String>,
}

pub(super) async fn show(
    State(app): AppRef,
    Query(page): Query<Page>,
    request: Request,
) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(front(TODAY).show(&app, &parts, 200, None));
        };
        let input = IssueTodayInput {
            zone: None,
            limit: Some(20),
            cursor: page.cursor,
        };
        let data = match fetch(&app, &caller, Input::IssueToday(Box::new(input))).await {
            Err(ErrorCode::CursorExpired) => return Ok(redirect(TODAY)),
            result => result?,
        };
        let page: IssueTodayOutput =
            serde_json::from_value(data).map_err(|_| ErrorCode::Unavailable)?;
        let more = page.cursor.as_ref().map_or_else(String::new, |cursor| {
            format!(r#"<a href="/today?cursor={}">Show more</a>"#, esc(cursor))
        });
        let count = page.items.len() as i64 + i64::from(page.cursor.is_some());
        let day = page.day;
        let rows = list(
            &page.items,
            count,
            30_000,
            "Nothing planned or due.",
            &more,
            |i| {
                let chip = if i.due_on.is_some_and(|d| d < day) {
                    "Overdue"
                } else if i.due_on == Some(day) {
                    "Due today"
                } else if i.planned_on == Some(day) {
                    "Planned for today"
                } else {
                    "Carried over"
                };
                let mut detail = format!("Z-{}", i.number);
                if let Some(d) = i.planned_on {
                    let _ = write!(detail, " · Planned {d}");
                }
                if let Some(d) = i.due_on {
                    let _ = write!(detail, " · Due {d}");
                }
                Item {
                    href: format!("/issues/{}", i.id),
                    title: i.title.clone(),
                    detail,
                    from_agent: None,
                    chip: chip.into(),
                }
            },
        );
        let main = format!(
            r#"<section class="card"><h1>Today</h1><p>{day} · <a href="/slack">Time zone</a></p>{rows}</section>"#
        );
        Ok(shell(200, "Today", TODAY, 0, &main))
    };
    run.await.unwrap_or_else(failed)
}
