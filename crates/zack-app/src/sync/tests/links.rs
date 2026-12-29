//! Links between pages as version 1 wrote them, `[words](/wiki/address)`, under a real pointer.
use super::shown::Desk;
use super::*;

/// The first page of the wiki holds only this text.
fn page_with(md: &str) -> Desk {
    let mut d = Desk::new("i2");
    d.sync(|db| {
        let page = db.pages.iter_mut().find(|p| p.id == "payments").unwrap();
        Arc::make_mut(page).md = md.into();
    });
    d.ui.update(|s, tx| s.run(Act::OpenPage("payments".into()), tx));
    d.wait(0.5);
    d
}
/// Presses on the first letters of the first block.
fn press(d: &mut Desk) {
    let spot = crate::document::edit::Spot::from(d.ui.state.wiki.ed.doc.blocks[0].id);
    let key = crate::state::wiki::field_key(spot);
    let [x, y, ..] = d.rect(&key).unwrap();
    d.click_at(x + 12.0, y + 10.0);
    d.wait(0.1);
}
fn open(d: &Desk) -> &str {
    &d.ui.state.page
}

#[test]
fn a_link_of_version_1_opens_its_page_and_places_no_caret() {
    for md in [
        "[Refund rules](/wiki/refunds) for shops",
        "[Refund rules](/wiki/refunds#days) for shops",
        "[[refunds|Refund rules]] for shops",
    ] {
        let mut d = page_with(md);
        press(&mut d);
        assert_eq!(open(&d), "refunds", "{md}");
        assert!(d.ui.state.wiki.ed.focus.is_none(), "{md}");
    }
    // Beside the link the press is for the text.
    let mut d = page_with("Rules for shops [here](/wiki/refunds)");
    press(&mut d);
    assert_eq!(open(&d), "payments");
    assert!(d.ui.state.wiki.ed.focus.is_some());
}

/// A page that moved left its old address behind. Only the server knows those.
#[test]
fn an_address_nobody_knows_here_is_asked_for() {
    for (found, opens, says) in [
        (Ok(Some("refunds".to_string())), "refunds", ""),
        (Ok(None), "payments", "not in your workspace"),
        (
            Err("This link needs a connection".into()),
            "payments",
            "needs a connection",
        ),
    ] {
        let mut d = page_with("[Refund rules](/wiki/old/refunds) for shops");
        press(&mut d);
        assert_eq!(open(&d), "payments");
        assert!(
            d.ui.state.wiki.ed.focus.is_none(),
            "the caret went into the link"
        );
        assert_eq!(d.finds(), ["old/refunds"]);
        d.tell(News::Page {
            address: "old/refunds".into(),
            found,
        });
        d.sync(|_| {});
        assert_eq!(open(&d), opens);
        assert!(d.toast().contains(says), "said “{}”", d.toast());
    }
    // Whoever went on meanwhile stays there.
    let mut d = page_with("[Refund rules](/wiki/old/refunds) for shops");
    press(&mut d);
    d.ui.update(|s, tx| s.run(Act::OpenPage("webhooks".into()), tx));
    d.tell(News::Page {
        address: "old/refunds".into(),
        found: Ok(Some("refunds".into())),
    });
    d.sync(|_| {});
    assert_eq!(open(&d), "webhooks");
}

/// Links that lead nowhere say so and place no caret either.
#[test]
fn a_link_that_leads_nowhere_says_so() {
    let mut d = page_with("[Old file](file:///tmp/x) for shops");
    press(&mut d);
    assert!(d.toast().contains("cannot open"), "said “{}”", d.toast());
    assert!(d.ui.state.wiki.ed.focus.is_none());
}
